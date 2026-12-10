use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::pbkdf2;
use aws_lc_rs::rand::{self, SystemRandom};

use crate::key_value::{self, from_hex, to_hex};
use crate::storage::{read_if_present, remove_if_present, write_atomically};
use crate::{Error, ErrorKind, Result};

// Constants

pub const VAULT_FILE: &str = "secrets.vault";
pub const DEFAULT_ITERATIONS: u32 = 600_000;
const LOCK_FILE: &str = "secrets.vault.lock";
const FORMAT: &str = "hoplix-vault-1";
pub(crate) const KDF: &str = "pbkdf2-hmac-sha256";
pub(crate) const CIPHER: &str = "aes-256-gcm";
pub(crate) const SALT_LENGTH: usize = 32;
pub(crate) const KEY_LENGTH: usize = 32;
const CHECK_NAME: &str = "check";
const CHECK_TEXT: &[u8] = b"hoplix";
const ENTRY_PREFIX: &str = "entry.";

// Types

type Entries = BTreeMap<String, Vec<u8>>;

#[derive(Clone)]
pub struct Vault {
    path: PathBuf,
    iterations: NonZeroU32,
    salt: Vec<u8>,
    key: [u8; KEY_LENGTH],
    check: Vec<u8>,
    entries: Entries,
}

struct VaultFile {
    iterations: NonZeroU32,
    salt: Vec<u8>,
    check: Vec<u8>,
    entries: Entries,
}

/// Keeps programs and windows from reading or saving the vault while another one saves it. The
/// lock is taken on a file of its own, because saving replaces the vault file and a lock on it
/// would stay with the replaced copy. Where locking is impossible, such as in a read-only folder,
/// the vault still works without it; the error of the actual read or write is the one that counts.
struct FileLock {
    _file: Option<File>,
}

// Lifecycle

impl Vault {
    pub fn path_in(directory: &Path) -> PathBuf {
        directory.join(VAULT_FILE)
    }

    pub fn exists(directory: &Path) -> bool {
        Self::path_in(directory).is_file()
    }

    pub fn create(directory: &Path, password: &str) -> Result<Self> {
        Self::create_with_iterations(directory, password, DEFAULT_ITERATIONS)
    }

    pub fn create_with_iterations(
        directory: &Path,
        password: &str,
        iterations: u32,
    ) -> Result<Self> {
        if password.is_empty() {
            return Err(Error::new(ErrorKind::WrongMasterPassword, "empty"));
        }
        let path = Self::path_in(directory);
        if path.exists() {
            return Err(Error::new(ErrorKind::AlreadyExists, path.to_string_lossy()));
        }
        let iterations = NonZeroU32::new(iterations)
            .ok_or_else(|| Error::new(ErrorKind::Other, "iterations"))?;
        let salt = random_bytes::<SALT_LENGTH>()?.to_vec();
        let key = derive_key(password, &salt, iterations);
        let check = seal(&key, CHECK_NAME, CHECK_TEXT)?;
        let vault = Self {
            path,
            iterations,
            salt,
            key,
            check,
            entries: Entries::new(),
        };
        fs::create_dir_all(directory)
            .map_err(|error| Error::from_io(&error, &directory.to_string_lossy()))?;
        let _lock = FileLock::creating(&vault.path);
        // Another program may have created the vault while the key was derived.
        if vault.path.exists() {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                vault.path.to_string_lossy(),
            ));
        }
        vault.write(&vault.entries)?;
        Ok(vault)
    }

    pub fn unlock(directory: &Path, password: &str) -> Result<Self> {
        let path = Self::path_in(directory);
        let file = {
            let _lock = FileLock::shared(&path);
            VaultFile::read(&path)?
        }
        .ok_or_else(|| {
            Error::from_io(
                &io::Error::from(io::ErrorKind::NotFound),
                &path.to_string_lossy(),
            )
        })?;
        let key = derive_key(password, &file.salt, file.iterations);
        if !opens_check(&key, &file.check) {
            return Err(Error::new(ErrorKind::WrongMasterPassword, ""));
        }
        Ok(Self {
            path,
            iterations: file.iterations,
            salt: file.salt,
            key,
            check: file.check,
            entries: file.entries,
        })
    }

    // Entries

    pub fn names(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    pub fn get(&self, name: &str) -> Result<Option<String>> {
        // The file also has the secrets that other programs or windows saved since unlocking. If
        // it is gone or has another master password, the entries read when unlocking still apply.
        let stored = self.read_stored().ok().flatten();
        let Some(sealed) = stored.as_ref().unwrap_or(&self.entries).get(name) else {
            return Ok(None);
        };
        let plain = open(&self.key, name, sealed).ok_or_else(|| damaged(&self.path))?;
        String::from_utf8(plain)
            .map(Some)
            .map_err(|_| damaged(&self.path))
    }

    pub fn set(&mut self, name: &str, secret: &str) -> Result<()> {
        if !is_valid_name(name) {
            return Err(Error::new(
                ErrorKind::Other,
                format!("invalid name: {name}"),
            ));
        }
        let sealed = seal(&self.key, name, secret.as_bytes())?;
        self.change(|entries| {
            entries.insert(name.to_string(), sealed);
            true
        })
        .map(|_| ())
    }

    pub fn delete(&mut self, name: &str) -> Result<bool> {
        self.change(|entries| entries.remove(name).is_some())
    }

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) -> Result<usize> {
        let mut removed = 0;
        self.change(|entries| {
            let before = entries.len();
            entries.retain(|name, _| keep(name));
            removed = before - entries.len();
            removed > 0
        })?;
        Ok(removed)
    }

    /// Reads the entries again from the file; `false` if the file is gone.
    pub(crate) fn reload(&mut self) -> Result<bool> {
        let Some(entries) = self.read_stored()? else {
            return Ok(false);
        };
        self.entries = entries;
        Ok(true)
    }

    pub fn change_password(&mut self, password: &str) -> Result<()> {
        if password.is_empty() {
            return Err(Error::new(ErrorKind::WrongMasterPassword, "empty"));
        }
        let salt = random_bytes::<SALT_LENGTH>()?.to_vec();
        let key = derive_key(password, &salt, self.iterations);
        let check = seal(&key, CHECK_NAME, CHECK_TEXT)?;
        let _lock = FileLock::exclusive(&self.path);
        let stored = self.stored()?.ok_or_else(|| replaced(&self.path))?;
        let mut entries = Entries::new();
        for (name, sealed) in &stored {
            let plain = open(&self.key, name, sealed).ok_or_else(|| damaged(&self.path))?;
            entries.insert(name.clone(), seal(&key, name, &plain)?);
        }
        let changed = Self {
            path: self.path.clone(),
            iterations: self.iterations,
            salt,
            key,
            check,
            entries,
        };
        changed.write(&changed.entries)?;
        *self = changed;
        Ok(())
    }

    /// Removes the vault file unless another program or window saved secrets in it since they
    /// were read; returns whether the file is gone.
    pub(crate) fn remove_if_unchanged(&self) -> Result<bool> {
        let _lock = FileLock::exclusive(&self.path);
        if self
            .stored()?
            .is_some_and(|entries| entries != self.entries)
        {
            return Ok(false);
        }
        remove_if_present(&self.path)
            .map_err(|error| Error::from_io(&error, &self.path.to_string_lossy()))?;
        // Whoever waits for the lock meanwhile finds no vault and changes nothing.
        let _ = remove_if_present(&lock_path(&self.path));
        Ok(true)
    }

    // Storage

    /// Applies a change to the entries in the file instead of the copy in memory, so that secrets
    /// that other programs or windows saved meanwhile are kept.
    fn change(&mut self, edit: impl FnOnce(&mut Entries) -> bool) -> Result<bool> {
        let _lock = FileLock::exclusive(&self.path);
        let stored = self.stored()?.ok_or_else(|| replaced(&self.path))?;
        let mut entries = stored.clone();
        if !edit(&mut entries) {
            self.entries = stored;
            return Ok(false);
        }
        let written = self.write(&entries);
        self.entries = if written.is_ok() { entries } else { stored };
        written.map(|()| true)
    }

    fn read_stored(&self) -> Result<Option<Entries>> {
        let _lock = FileLock::shared(&self.path);
        self.stored()
    }

    /// The entries in the file, `None` if there is none. A file with another master password, set
    /// by another program or window, is refused: this vault can neither read nor extend it.
    fn stored(&self) -> Result<Option<Entries>> {
        let Some(file) = VaultFile::read(&self.path)? else {
            return Ok(None);
        };
        if file.iterations != self.iterations
            || file.salt != self.salt
            || !opens_check(&self.key, &file.check)
        {
            return Err(replaced(&self.path));
        }
        Ok(Some(file.entries))
    }

    fn write(&self, entries: &Entries) -> Result<()> {
        let text = VaultFile::text(self.iterations, &self.salt, &self.check, entries);
        write_atomically(&self.path, text.as_bytes())
            .map_err(|error| Error::from_io(&error, &self.path.to_string_lossy()))
    }
}

impl fmt::Debug for Vault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Vault")
            .field("path", &self.path)
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

// Locking

impl FileLock {
    fn shared(vault: &Path) -> Self {
        Self::existing(vault, File::lock_shared)
    }

    fn exclusive(vault: &Path) -> Self {
        Self::existing(vault, File::lock)
    }

    fn creating(vault: &Path) -> Self {
        Self::acquire(vault, File::lock)
    }

    fn existing(vault: &Path, lock: fn(&File) -> io::Result<()>) -> Self {
        // Without a vault there is nothing to protect, and no lock file is left behind.
        if !vault.is_file() {
            return Self { _file: None };
        }
        Self::acquire(vault, lock)
    }

    fn acquire(vault: &Path, lock: fn(&File) -> io::Result<()>) -> Self {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path(vault))
            .and_then(|file| lock(&file).map(|()| file));
        Self { _file: file.ok() }
    }
}

fn lock_path(vault: &Path) -> PathBuf {
    vault.with_file_name(LOCK_FILE)
}

// File format

impl VaultFile {
    /// The saved vault, `None` if there is none.
    fn read(path: &Path) -> Result<Option<Self>> {
        let text = read_if_present(path)
            .map_err(|error| Error::from_io(&error, &path.to_string_lossy()))?;
        text.map(|text| Self::parse(&text).ok_or_else(|| damaged(path)))
            .transpose()
    }

    fn parse(text: &str) -> Option<Self> {
        let pairs = key_value::parse(text);
        let value = |key: &str| {
            pairs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };
        if value("format")? != FORMAT || value("kdf")? != KDF || value("cipher")? != CIPHER {
            return None;
        }
        let iterations = NonZeroU32::new(value("iterations")?.parse().ok()?)?;
        let salt = from_hex(value("salt")?).filter(|salt| !salt.is_empty())?;
        let check = from_hex(value("check")?)?;
        let mut entries = Entries::new();
        for (key, value) in &pairs {
            if let Some(name) = key.strip_prefix(ENTRY_PREFIX) {
                entries.insert(name.to_string(), from_hex(value)?);
            }
        }
        Some(Self {
            iterations,
            salt,
            check,
            entries,
        })
    }

    fn text(iterations: NonZeroU32, salt: &[u8], check: &[u8], entries: &Entries) -> String {
        let mut pairs = vec![
            ("format", FORMAT.to_string()),
            ("kdf", KDF.to_string()),
            ("cipher", CIPHER.to_string()),
            ("iterations", iterations.to_string()),
            ("salt", to_hex(salt)),
            ("check", to_hex(check)),
        ];
        let entries: Vec<(String, String)> = entries
            .iter()
            .map(|(name, sealed)| (format!("{ENTRY_PREFIX}{name}"), to_hex(sealed)))
            .collect();
        pairs.extend(
            entries
                .iter()
                .map(|(key, value)| (key.as_str(), value.clone())),
        );
        format!(
            "# Hoplix encrypted secrets. Do not edit.\n{}",
            key_value::write(&pairs)
        )
    }
}

// Cryptography

pub(crate) fn derive_key(password: &str, salt: &[u8], iterations: NonZeroU32) -> [u8; KEY_LENGTH] {
    let mut key = [0u8; KEY_LENGTH];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        salt,
        password.as_bytes(),
        &mut key,
    );
    key
}

fn cipher(key: &[u8; KEY_LENGTH]) -> Result<LessSafeKey> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| Error::new(ErrorKind::Other, "cipher"))
}

fn associated_data(name: &str) -> Vec<u8> {
    format!("{FORMAT}:{name}").into_bytes()
}

pub(crate) fn seal(key: &[u8; KEY_LENGTH], name: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let nonce_bytes = random_bytes::<NONCE_LEN>()?;
    let mut data = plain.to_vec();
    cipher(key)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(associated_data(name)),
            &mut data,
        )
        .map_err(|_| Error::new(ErrorKind::Other, "encryption failed"))?;
    let mut sealed = nonce_bytes.to_vec();
    sealed.extend_from_slice(&data);
    Ok(sealed)
}

pub(crate) fn open(key: &[u8; KEY_LENGTH], name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, data) = sealed.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut data = data.to_vec();
    let plain = cipher(key)
        .ok()?
        .open_in_place(nonce, Aad::from(associated_data(name)), &mut data)
        .ok()?;
    Some(plain.to_vec())
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    rand::generate::<[u8; N]>(&SystemRandom::new())
        .map(|random| random.expose())
        .map_err(|_| Error::new(ErrorKind::Other, "no random numbers available"))
}

// Helpers

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != CHECK_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
}

fn opens_check(key: &[u8; KEY_LENGTH], check: &[u8]) -> bool {
    open(key, CHECK_NAME, check).is_some_and(|text| text == CHECK_TEXT)
}

/// The vault file was removed or got another master password in another program or window, so
/// this vault has to be unlocked again.
fn replaced(path: &Path) -> Error {
    Error::new(
        ErrorKind::VaultLocked,
        format!("{}: changed by another program", path.to_string_lossy()),
    )
}

fn damaged(path: &Path) -> Error {
    Error::new(
        ErrorKind::Other,
        format!("{}: the file is damaged", path.to_string_lossy()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temporary_directory;
    use crate::test_support::test_password;

    const FAST: u32 = 1_000;

    // Round trip

    #[test]
    fn secrets_survive_locking_and_unlocking() {
        let directory = temporary_directory("vault", "round-trip");
        let password = test_password();
        let secret: String = test_password().chars().chain(['ä', 'ö', '🔑']).collect();
        let mut vault =
            Vault::create_with_iterations(&directory, &password, FAST).expect("created");
        vault.set("site/abc", &secret).expect("stored");
        vault.set("site/def", &test_password()).expect("stored");
        assert!(vault.delete("site/def").expect("deleted"));
        assert!(!vault.delete("site/def").expect("deleted twice"));

        let text = fs::read_to_string(Vault::path_in(&directory)).expect("file exists");
        assert!(!text.contains(&secret) && !text.contains(&password));
        assert!(text.contains("iterations = 1000"));

        let unlocked = Vault::unlock(&directory, &password).expect("unlocked");
        assert!(
            unlocked.get("site/abc").expect("readable") == Some(secret),
            "the unlocked secret differs"
        );
        assert!(
            unlocked.get("site/def").expect("readable").is_none(),
            "an unknown name has a secret"
        );
        assert_eq!(unlocked.names(), ["site/abc"]);
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn wrong_passwords_are_refused() {
        let directory = temporary_directory("vault", "wrong");
        let password = test_password();
        let mut characters = password.chars();
        let variant: String = characters
            .next()
            .map(|first| first.to_ascii_uppercase())
            .into_iter()
            .chain(characters)
            .collect();
        assert!(variant != password, "the variant equals the password");
        assert!(variant.eq_ignore_ascii_case(&password));
        Vault::create_with_iterations(&directory, &password, FAST).expect("created");
        let error = Vault::unlock(&directory, &variant).expect_err("unlocked");
        assert_eq!(error.kind(), ErrorKind::WrongMasterPassword);
        assert!(Vault::create_with_iterations(&directory, &test_password(), FAST).is_err());
        assert_eq!(
            Vault::unlock(&temporary_directory("vault", "missing"), &test_password())
                .expect_err("opened")
                .kind(),
            ErrorKind::NotFound
        );
        let empty = String::new();
        assert!(
            Vault::create_with_iterations(&temporary_directory("vault", "empty"), &empty, FAST)
                .is_err()
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    // Tampering

    #[test]
    fn tampered_entries_are_detected() {
        let directory = temporary_directory("vault", "tamper");
        let password = test_password();
        let untouched = test_password();
        let mut vault =
            Vault::create_with_iterations(&directory, &password, FAST).expect("created");
        vault.set("site/a", &test_password()).expect("stored");
        vault.set("site/b", &untouched).expect("stored");
        let path = Vault::path_in(&directory);
        let original = fs::read_to_string(&path).expect("file exists");

        let line = |name: &str| {
            original
                .lines()
                .find(|line| line.starts_with(&format!("entry.{name} =")))
                .expect("entry exists")
                .to_string()
        };
        let value_a = line("site/a")
            .split_once(" = ")
            .expect("pair")
            .1
            .to_string();
        let value_b = line("site/b")
            .split_once(" = ")
            .expect("pair")
            .1
            .to_string();
        let swapped = original
            .replace(&value_a, "SWAP")
            .replace(&value_b, &value_a)
            .replace("SWAP", &value_b);
        fs::write(&path, swapped).expect("writing failed");
        let vault = Vault::unlock(&directory, &password).expect("header intact");
        assert!(vault.get("site/a").is_err());

        let mut flipped = value_a.clone().into_bytes();
        let last = flipped.len() - 1;
        flipped[last] = if flipped[last] == b'0' { b'1' } else { b'0' };
        let flipped = String::from_utf8(flipped).expect("ascii");
        fs::write(&path, original.replace(&value_a, &flipped)).expect("writing failed");
        let vault = Vault::unlock(&directory, &password).expect("header intact");
        assert!(vault.get("site/a").is_err());
        assert!(
            vault.get("site/b").expect("intact") == Some(untouched),
            "the untouched secret differs"
        );

        fs::write(
            &path,
            original.replace("iterations = 1000", "iterations = 999"),
        )
        .expect("writing failed");
        assert_eq!(
            Vault::unlock(&directory, &password)
                .expect_err("opened")
                .kind(),
            ErrorKind::WrongMasterPassword
        );
        fs::write(&path, "format = something-else\n").expect("writing failed");
        assert_eq!(
            Vault::unlock(&directory, &password)
                .expect_err("opened")
                .kind(),
            ErrorKind::Other
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    // Maintenance

    #[test]
    fn changing_the_password_keeps_the_secrets() {
        let directory = temporary_directory("vault", "change");
        let old = test_password();
        let new = test_password();
        let kept = test_password();
        let later = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &old, FAST).expect("created");
        vault.set("site/a", &kept).expect("stored");
        vault.change_password(&new).expect("changed");
        assert_eq!(
            Vault::unlock(&directory, &old)
                .expect_err("old works")
                .kind(),
            ErrorKind::WrongMasterPassword
        );
        let mut vault = Vault::unlock(&directory, &new).expect("new works");
        assert!(
            vault.get("site/a").expect("readable") == Some(kept),
            "the secret changed with the password"
        );
        let empty = String::new();
        assert!(vault.change_password(&empty).is_err());

        vault.set("site/b", &later).expect("stored");
        assert_eq!(vault.retain(|name| name == "site/b").expect("pruned"), 1);
        assert_eq!(vault.names(), ["site/b"]);
        assert!(vault.set("check", &test_password()).is_err());
        assert!(vault.set("bad name", &test_password()).is_err());

        let debug = format!("{vault:?}");
        assert!(!debug.contains(&later));
        assert!(vault.remove_if_unchanged().expect("removed"));
        assert!(!Vault::exists(&directory));
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_failed_password_change_keeps_the_old_password() {
        let directory = temporary_directory("vault", "change-failed");
        let old = test_password();
        let new = test_password();
        let later = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &old, FAST).expect("created");
        vault.set("site/a", &test_password()).expect("stored");
        let stored = fs::read(Vault::path_in(&directory)).expect("readable");
        fs::remove_dir_all(&directory).expect("removing failed");
        fs::write(&directory, "").expect("blocking failed");

        assert!(vault.change_password(&new).is_err());

        fs::remove_file(&directory).expect("unblocking failed");
        fs::create_dir_all(&directory).expect("creating failed");
        fs::write(Vault::path_in(&directory), stored).expect("restoring failed");
        vault.set("site/b", &later).expect("stored");
        let vault = Vault::unlock(&directory, &old).expect("old still works");
        assert!(
            vault.get("site/b").expect("readable") == Some(later),
            "the secret saved after the failed change differs"
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    // Other programs and windows

    #[test]
    fn changes_keep_what_other_programs_saved() {
        let directory = temporary_directory("vault", "shared");
        let password = test_password();
        let first_secret = test_password();
        let second_secret = test_password();
        let mut first =
            Vault::create_with_iterations(&directory, &password, FAST).expect("created");
        first.set("site/a", &first_secret).expect("stored");
        let mut second = Vault::unlock(&directory, &password).expect("unlocked");

        first.set("site/b", &first_secret).expect("stored");
        second.set("site/c", &second_secret).expect("stored");
        assert!(
            second.get("site/b").expect("readable").as_deref() == Some(first_secret.as_str()),
            "the second vault misses the secret saved by the first"
        );
        assert_eq!(second.names(), ["site/a", "site/b", "site/c"]);

        assert!(first.delete("site/a").expect("deleted"));
        assert!(!second.delete("site/a").expect("deleted twice"));
        second.set("site/d", &second_secret).expect("stored");
        assert_eq!(first.retain(|name| name != "site/c").expect("pruned"), 1);
        let unlocked = Vault::unlock(&directory, &password).expect("unlocked");
        assert_eq!(unlocked.names(), ["site/b", "site/d"]);
        assert!(
            unlocked.get("site/d").expect("readable").as_deref() == Some(second_secret.as_str()),
            "the secret saved by the second vault is lost"
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_password_changed_elsewhere_is_not_undone() {
        let directory = temporary_directory("vault", "changed-elsewhere");
        let old = test_password();
        let new = test_password();
        let secret = test_password();
        let mut first = Vault::create_with_iterations(&directory, &old, FAST).expect("created");
        first.set("site/a", &secret).expect("stored");
        let mut second = Vault::unlock(&directory, &old).expect("unlocked");

        first.change_password(&new).expect("changed");
        let changed = fs::read(Vault::path_in(&directory)).expect("readable");
        for result in [
            second.set("site/b", &secret),
            second.delete("site/a").map(|_| ()),
            second.retain(|_| false).map(|_| ()),
            second.change_password(&test_password()),
        ] {
            assert_eq!(
                result.map_err(|error| error.kind()),
                Err(ErrorKind::VaultLocked)
            );
        }
        assert_eq!(
            fs::read(Vault::path_in(&directory)).expect("readable"),
            changed
        );
        assert!(
            second.get("site/a").expect("readable").as_deref() == Some(secret.as_str()),
            "the locked vault lost its secret"
        );
        let unlocked = Vault::unlock(&directory, &new).expect("new works");
        assert_eq!(unlocked.names(), ["site/a"]);
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_removed_vault_is_not_brought_back() {
        let directory = temporary_directory("vault", "removed-elsewhere");
        let password = test_password();
        let secret = test_password();
        let mut first =
            Vault::create_with_iterations(&directory, &password, FAST).expect("created");
        let mut second = Vault::unlock(&directory, &password).expect("unlocked");

        second.set("site/a", &secret).expect("stored");
        assert!(!first.remove_if_unchanged().expect("checked"));
        assert!(first.reload().expect("reloaded"));
        assert!(first.remove_if_unchanged().expect("removed"));
        assert!(!Vault::exists(&directory));
        assert!(!directory.join(LOCK_FILE).exists());

        assert_eq!(
            second.set("site/b", &secret).map_err(|error| error.kind()),
            Err(ErrorKind::VaultLocked)
        );
        assert!(!Vault::exists(&directory));
        assert!(!second.reload().expect("reloaded"));
        assert!(
            second.get("site/a").expect("readable").as_deref() == Some(secret.as_str()),
            "the removed vault lost its secret in memory"
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn simultaneous_changes_are_all_kept() {
        const WRITERS: usize = 6;
        const SECRETS: usize = 8;
        let directory = temporary_directory("vault", "simultaneous");
        let password = test_password();
        let secret = test_password();
        Vault::create_with_iterations(&directory, &password, FAST).expect("created");

        std::thread::scope(|scope| {
            for writer in 0..WRITERS {
                let directory = &directory;
                let password = &password;
                let secret = &secret;
                scope.spawn(move || {
                    let mut vault = Vault::unlock(directory, password).expect("unlocked");
                    for number in 0..SECRETS {
                        vault
                            .set(&format!("site/w{writer}-{number}"), secret)
                            .expect("stored");
                    }
                });
            }
        });

        let unlocked = Vault::unlock(&directory, &password).expect("unlocked");
        assert_eq!(unlocked.names().len(), WRITERS * SECRETS);
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
