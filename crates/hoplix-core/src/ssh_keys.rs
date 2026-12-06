use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use ring::rand::{SecureRandom, SystemRandom};
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::keys::ssh_key::{Cipher, Kdf, LineEnding};
use russh::keys::{PrivateKey, PublicKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::file_system::FileSystem;
use crate::{Error, ErrorKind, Result};

// Constants

pub const PUBLIC_KEY_EXTENSION: &str = "pub";
pub const AUTHORIZED_KEYS: &str = "authorized_keys";
pub const SSH_FOLDER: &str = ".ssh";
const AUTHORIZED_KEYS_BACKUP: &str = "authorized_keys.hoplix-backup";
const BCRYPT_ROUNDS: u32 = 16;
const SALT_LENGTH: usize = 16;
const SEED_LENGTH: usize = 32;
const MAX_AUTHORIZED_KEYS_SIZE: u64 = 1024 * 1024;
const SSH_FOLDER_MODE: u32 = 0o700;
const AUTHORIZED_KEYS_MODE: u32 = 0o600;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedKey {
    pub private_path: PathBuf,
    pub public_path: PathBuf,
    pub public_line: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedKey {
    pub line: String,
    pub algorithm: String,
    pub data: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInstall {
    Added,
    AlreadyPresent,
}

// Paths

pub fn public_key_path(private_path: &Path) -> PathBuf {
    let mut name = private_path.as_os_str().to_os_string();
    name.push(".");
    name.push(PUBLIC_KEY_EXTENSION);
    PathBuf::from(name)
}

pub fn private_key_path(public_path: &Path) -> Option<PathBuf> {
    let text = public_path.to_str()?;
    let stripped = text.strip_suffix(&format!(".{PUBLIC_KEY_EXTENSION}"))?;
    (!stripped.is_empty()).then(|| PathBuf::from(stripped))
}

pub fn existing_key_files(private_path: &Path) -> Vec<PathBuf> {
    [private_path.to_path_buf(), public_key_path(private_path)]
        .into_iter()
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect()
}

pub fn key_file_name(label: &str) -> String {
    let mut name = String::new();
    for character in label.trim().chars() {
        if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
            name.push(character.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    let name = name.trim_end_matches('_');
    if name.is_empty() {
        "hoplix_ed25519".to_string()
    } else {
        format!("hoplix_{name}_ed25519")
    }
}

// Generation

pub fn generate_key(
    private_path: &Path,
    comment: &str,
    passphrase: Option<&str>,
    overwrite: bool,
) -> Result<GeneratedKey> {
    let display = private_path.to_string_lossy().into_owned();
    if comment.contains(['\n', '\r']) {
        return Err(Error::new(ErrorKind::Other, "the comment must be one line"));
    }
    let public_path = public_key_path(private_path);
    if !overwrite && let Some(existing) = existing_key_files(private_path).first() {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            existing.to_string_lossy(),
        ));
    }
    let random = SystemRandom::new();
    let mut seed = zeroed_seed();
    fill(&random, &mut seed)?;
    let keypair = Ed25519Keypair::from_seed(&seed);
    seed.fill(0);
    let mut private_key = PrivateKey::new(KeypairData::Ed25519(keypair), comment.trim())
        .map_err(|error| key_error(&display, &error))?;
    let public = private_key.public_key().clone();
    let public_line = public
        .to_openssh()
        .map_err(|error| key_error(&display, &error))?;
    if let Some(passphrase) = passphrase.filter(|value| !value.is_empty()) {
        let mut salt = vec![0; SALT_LENGTH];
        fill(&random, &mut salt)?;
        let mut checkint = [0; 4];
        fill(&random, &mut checkint)?;
        let kdf = Kdf::Bcrypt {
            salt,
            rounds: BCRYPT_ROUNDS,
        };
        private_key = private_key
            .encrypt_with(
                Cipher::Aes256Ctr,
                kdf,
                u32::from_be_bytes(checkint),
                passphrase,
            )
            .map_err(|error| key_error(&display, &error))?;
    }
    let pem = private_key
        .to_openssh(LineEnding::LF)
        .map_err(|error| key_error(&display, &error))?;
    if let Some(folder) = private_path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        create_key_folder(folder)?;
    }
    write_private(private_path, pem.as_bytes(), overwrite)?;
    write_public(
        &public_path,
        format!("{public_line}\n").as_bytes(),
        overwrite,
    )?;
    Ok(GeneratedKey {
        private_path: private_path.to_path_buf(),
        public_path,
        public_line,
        fingerprint: crate::ssh::fingerprint(&public),
    })
}

fn zeroed_seed() -> [u8; SEED_LENGTH] {
    [0; SEED_LENGTH]
}

fn fill(random: &SystemRandom, buffer: &mut [u8]) -> Result<()> {
    random.fill(buffer).map_err(|_| {
        Error::new(
            ErrorKind::Other,
            "the system random number generator failed",
        )
    })
}

fn key_error(path: &str, error: &impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidKey, format!("{path}: {error}"))
}

fn create_key_folder(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let display = folder.to_string_lossy();
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(SSH_FOLDER_MODE);
    }
    builder
        .create(folder)
        .map_err(|error| Error::from_io(&error, &display))
}

fn write_private(path: &Path, contents: &[u8], overwrite: bool) -> Result<()> {
    let display = path.to_string_lossy();
    let mut options = OpenOptions::new();
    options.write(true);
    if overwrite {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| Error::from_io(&error, &display))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| Error::from_io(&error, &display))?;
    }
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(|error| Error::from_io(&error, &display))
}

fn write_public(path: &Path, contents: &[u8], overwrite: bool) -> Result<()> {
    let display = path.to_string_lossy();
    let mut options = OpenOptions::new();
    options.write(true);
    if overwrite {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options
        .open(path)
        .map_err(|error| Error::from_io(&error, &display))?;
    file.write_all(contents)
        .map_err(|error| Error::from_io(&error, &display))
}

// Public keys

pub fn parse_public_key(text: &str) -> Result<AuthorizedKey> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .ok_or_else(|| Error::new(ErrorKind::InvalidKey, "the public key file is empty"))?;
    let key = PublicKey::from_openssh(line).map_err(|error| key_error("public key", &error))?;
    let mut parts = line.split_whitespace();
    let algorithm = parts.next().unwrap_or_default().to_string();
    let data = parts.next().unwrap_or_default().to_string();
    let line = key
        .to_openssh()
        .map_err(|error| key_error("public key", &error))?;
    Ok(AuthorizedKey {
        line,
        algorithm,
        data,
        fingerprint: crate::ssh::fingerprint(&key),
    })
}

pub fn read_public_key(path: &Path) -> Result<AuthorizedKey> {
    let display = path.to_string_lossy();
    let metadata = fs::metadata(path).map_err(|error| Error::from_io(&error, &display))?;
    if metadata.len() > MAX_AUTHORIZED_KEYS_SIZE {
        return Err(Error::new(ErrorKind::InvalidKey, display));
    }
    let text = fs::read_to_string(path).map_err(|error| Error::from_io(&error, &display))?;
    if text.contains("PRIVATE KEY") {
        return Err(Error::new(
            ErrorKind::InvalidKey,
            format!("{display}: this is a private key, choose the .pub file"),
        ));
    }
    parse_public_key(&text).map_err(|error| {
        Error::new(
            ErrorKind::InvalidKey,
            format!("{display}: {}", error.detail()),
        )
    })
}

pub fn public_key_fingerprint(text: &str) -> Option<String> {
    parse_public_key(text).ok().map(|key| key.fingerprint)
}

// Authorized keys

pub fn contains_key(authorized_keys: &str, key: &AuthorizedKey) -> bool {
    authorized_keys.lines().any(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return false;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        tokens
            .windows(2)
            .any(|pair| pair[0] == key.algorithm && pair[1] == key.data)
    })
}

pub fn addition(authorized_keys: &str, key: &AuthorizedKey) -> Option<String> {
    if contains_key(authorized_keys, key) {
        return None;
    }
    let separator = if authorized_keys.is_empty() || authorized_keys.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    Some(format!("{separator}{}\n", key.line))
}

pub async fn install_public_key(
    file_system: &dyn FileSystem,
    key: &AuthorizedKey,
) -> Result<KeyInstall> {
    let home = file_system.home().await?;
    let folder = file_system.join(&home, SSH_FOLDER);
    match file_system.metadata(&folder).await {
        Ok(entry) if entry.is_directory() => {}
        Ok(_) => return Err(Error::new(ErrorKind::NotADirectory, folder)),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            file_system.create_directory(&folder).await?;
            if file_system.can_set_permissions() {
                file_system
                    .set_permissions(&folder, SSH_FOLDER_MODE)
                    .await?;
            }
        }
        Err(error) => return Err(error),
    }
    let path = file_system.join(&folder, AUTHORIZED_KEYS);
    let existing = match file_system.metadata(&path).await {
        Ok(entry) if entry.is_directory() => {
            return Err(Error::new(ErrorKind::NotADirectory, path));
        }
        Ok(entry) => Some(entry),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let Some(entry) = existing else {
        write_remote(file_system, &path, 0, key.line.as_bytes(), true).await?;
        if file_system.can_set_permissions() {
            file_system
                .set_permissions(&path, AUTHORIZED_KEYS_MODE)
                .await?;
        }
        return Ok(KeyInstall::Added);
    };
    let current = read_remote(file_system, &path).await?;
    let Some(added) = addition(&current, key) else {
        return Ok(KeyInstall::AlreadyPresent);
    };
    // Without appending the file is rewritten from the start; a copy of the old contents keeps the
    // other keys if the transfer breaks off and leaves the file cut short.
    let mut backup = None;
    if file_system.can_append() {
        let size = u64::try_from(current.len()).unwrap_or(u64::MAX);
        write_remote(file_system, &path, size, added.as_bytes(), false).await?;
    } else {
        let copy = file_system.join(&folder, AUTHORIZED_KEYS_BACKUP);
        // A backup left by an earlier attempt may hold the only intact copy of the keys, while
        // `current` may be the cut-short file; it must not be overwritten.
        match file_system.metadata(&copy).await {
            Ok(_) => return Err(earlier_backup(&path, &copy)),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if let Err(error) = write_remote(file_system, &copy, 0, current.as_bytes(), false).await {
            let _ = file_system.remove_file(&copy).await;
            return Err(error);
        }
        let contents = format!("{current}{added}");
        let rewritten = rewrite_remote(file_system, &path, contents.as_bytes(), entry.permissions);
        if let Err(error) = rewritten.await {
            let restored = write_remote(file_system, &path, 0, current.as_bytes(), false).await;
            if restored.is_ok() {
                let _ = file_system.remove_file(&copy).await;
                return Err(not_added(&path, None, Some(&error)));
            }
            return Err(not_added(&path, Some(&copy), Some(&error)));
        }
        backup = Some(copy);
    }
    let added = read_remote(file_system, &path)
        .await
        .is_ok_and(|written| contains_key(&written, key) && written.starts_with(&current));
    if !added {
        return Err(not_added(&path, backup.as_deref(), None));
    }
    if let Some(copy) = &backup {
        let _ = file_system.remove_file(copy).await;
    }
    Ok(KeyInstall::Added)
}

async fn rewrite_remote(
    file_system: &dyn FileSystem,
    path: &str,
    contents: &[u8],
    mode: Option<u32>,
) -> Result<()> {
    write_remote(file_system, path, 0, contents, false).await?;
    if let Some(mode) = mode.filter(|_| file_system.can_set_permissions()) {
        file_system.set_permissions(path, mode).await?;
    }
    Ok(())
}

fn not_added(path: &str, backup: Option<&str>, cause: Option<&Error>) -> Error {
    let mut message = format!("{path}: the key could not be added");
    if let Some(cause) = cause {
        message.push_str(&format!(" ({cause})"));
    }
    if let Some(backup) = backup {
        message.push_str(&format!("; the previous contents are kept in {backup}"));
    }
    Error::new(ErrorKind::Other, message)
}

fn earlier_backup(path: &str, backup: &str) -> Error {
    Error::new(
        ErrorKind::Other,
        format!(
            "{path}: the key could not be added; {backup} from an earlier attempt may hold the \
             only complete copy of the keys, check it and remove it first"
        ),
    )
}

async fn read_remote(file_system: &dyn FileSystem, path: &str) -> Result<String> {
    let mut reader = file_system.open_read(path, 0).await?;
    let mut bytes = Vec::new();
    (&mut reader)
        .take(MAX_AUTHORIZED_KEYS_SIZE + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| Error::from_io(&error, path))?;
    if bytes.len() as u64 > MAX_AUTHORIZED_KEYS_SIZE {
        return Err(Error::new(
            ErrorKind::Other,
            format!("{path}: the file is too large"),
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        Error::new(
            ErrorKind::Other,
            format!("{path}: the file is not UTF-8 text"),
        )
    })
}

async fn write_remote(
    file_system: &dyn FileSystem,
    path: &str,
    offset: u64,
    contents: &[u8],
    with_newline: bool,
) -> Result<()> {
    let mut writer = file_system.open_write(path, offset).await?;
    writer
        .write_all(contents)
        .await
        .map_err(|error| Error::from_io(&error, path))?;
    if with_newline {
        writer
            .write_all(b"\n")
            .await
            .map_err(|error| Error::from_io(&error, path))?;
    }
    writer
        .shutdown()
        .await
        .map_err(|error| Error::from_io(&error, path))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::LocalFileSystem;
    use crate::test_support::test_password;

    // Helpers

    #[derive(Debug)]
    struct Home {
        root: PathBuf,
        append: bool,
        failing_writes: AtomicUsize,
    }

    impl FileSystem for Home {
        fn home(&self) -> crate::BoxFuture<'_, Result<String>> {
            let home = self.root.to_string_lossy().into_owned();
            Box::pin(async move { Ok(home) })
        }

        fn list(&self, path: &str) -> crate::BoxFuture<'_, Result<Vec<crate::Entry>>> {
            LocalFileSystem.list(path)
        }

        fn metadata(&self, path: &str) -> crate::BoxFuture<'_, Result<crate::Entry>> {
            LocalFileSystem.metadata(path)
        }

        fn create_directory(&self, path: &str) -> crate::BoxFuture<'_, Result<()>> {
            LocalFileSystem.create_directory(path)
        }

        fn remove_file(&self, path: &str) -> crate::BoxFuture<'_, Result<()>> {
            LocalFileSystem.remove_file(path)
        }

        fn remove_directory(&self, path: &str) -> crate::BoxFuture<'_, Result<()>> {
            LocalFileSystem.remove_directory(path)
        }

        fn rename(&self, from: &str, to: &str) -> crate::BoxFuture<'_, Result<()>> {
            LocalFileSystem.rename(from, to)
        }

        fn open_read(
            &self,
            path: &str,
            offset: u64,
        ) -> crate::BoxFuture<'_, Result<crate::Reader>> {
            LocalFileSystem.open_read(path, offset)
        }

        fn open_write(
            &self,
            path: &str,
            offset: u64,
        ) -> crate::BoxFuture<'_, Result<crate::Writer>> {
            let failing = self.failing_writes.load(Ordering::SeqCst);
            if failing > 0 && path.ends_with(AUTHORIZED_KEYS) {
                self.failing_writes.store(failing - 1, Ordering::SeqCst);
                let path = path.to_string();
                return Box::pin(async move { Err(Error::new(ErrorKind::ConnectionFailed, path)) });
            }
            LocalFileSystem.open_write(path, offset)
        }

        fn can_append(&self) -> bool {
            self.append
        }

        fn can_set_permissions(&self) -> bool {
            LocalFileSystem.can_set_permissions()
        }

        fn set_permissions(&self, path: &str, mode: u32) -> crate::BoxFuture<'_, Result<()>> {
            LocalFileSystem.set_permissions(path, mode)
        }

        fn join(&self, base: &str, name: &str) -> String {
            LocalFileSystem.join(base, name)
        }

        fn parent(&self, path: &str) -> Option<String> {
            LocalFileSystem.parent(path)
        }
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hoplix-keys-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("creating the test folder failed");
        path
    }

    fn generated(folder: &Path, passphrase: Option<&str>) -> GeneratedKey {
        generate_key(
            &folder.join("keys").join("hoplix_demo_ed25519"),
            "demo@files.example.test",
            passphrase,
            false,
        )
        .expect("generating the key failed")
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("creating the runtime failed")
            .block_on(future)
    }

    // Generation

    #[test]
    fn generated_keys_load_with_the_key_loader() {
        let root = folder("plain");
        let key = generated(&root, None);
        let loaded = russh::keys::load_secret_key(&key.private_path, None).expect("loading failed");
        assert_eq!(loaded.algorithm(), russh::keys::Algorithm::Ed25519);
        assert_eq!(
            crate::ssh::fingerprint(loaded.public_key()),
            key.fingerprint
        );
        assert!(key.fingerprint.starts_with("SHA256:"));
        let pem = fs::read_to_string(&key.private_path).expect("reading failed");
        assert!(pem.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\n"));
        let public = fs::read_to_string(&key.public_path).expect("reading failed");
        assert_eq!(public, format!("{}\n", key.public_line));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn public_keys_use_the_openssh_format() {
        let root = folder("format");
        let key = generated(&root, None);
        let parts: Vec<&str> = key.public_line.split(' ').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "ssh-ed25519");
        assert!(parts[1].starts_with("AAAAC3NzaC1lZDI1NTE5"));
        assert_eq!(parts[2], "demo@files.example.test");
        assert_eq!(
            key.public_path,
            root.join("keys").join("hoplix_demo_ed25519.pub")
        );
        let parsed = read_public_key(&key.public_path).expect("parsing failed");
        assert_eq!(parsed.fingerprint, key.fingerprint);
        assert_eq!(parsed.line, key.public_line);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn encrypted_keys_need_the_passphrase() {
        let root = folder("encrypted");
        let passphrase = test_password();
        let key = generated(&root, Some(&passphrase));
        assert!(key.public_line.ends_with(" demo@files.example.test"));
        let pem = fs::read_to_string(&key.private_path).expect("reading failed");
        let parsed = PrivateKey::from_openssh(&pem).expect("parsing failed");
        assert!(parsed.is_encrypted());
        assert_eq!(parsed.cipher(), Cipher::Aes256Ctr);
        assert!(matches!(parsed.kdf(), Kdf::Bcrypt { rounds: 16, salt } if salt.len() == 16));
        assert!(russh::keys::load_secret_key(&key.private_path, None).is_err());
        assert!(russh::keys::load_secret_key(&key.private_path, Some(&test_password())).is_err());
        let loaded = russh::keys::load_secret_key(&key.private_path, Some(&passphrase))
            .expect("loading failed");
        assert_eq!(
            crate::ssh::fingerprint(loaded.public_key()),
            key.fingerprint
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn existing_files_are_kept_unless_overwriting_is_confirmed() {
        let root = folder("existing");
        let first = generated(&root, None);
        let error = generate_key(&first.private_path, "demo", None, false)
            .expect_err("an existing key was replaced");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read_to_string(&first.public_path).expect("reading failed"),
            format!("{}\n", first.public_line)
        );
        fs::remove_file(&first.private_path).expect("removing failed");
        let error = generate_key(&first.private_path, "demo", None, false)
            .expect_err("an existing public key was replaced");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert!(!first.private_path.exists());
        let second =
            generate_key(&first.private_path, "demo", None, true).expect("overwriting failed");
        assert_ne!(second.fingerprint, first.fingerprint);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn private_keys_are_only_readable_by_the_owner() {
        use std::os::unix::fs::PermissionsExt;

        let root = folder("mode");
        let key = generated(&root, None);
        let mode = |path: &Path| {
            fs::metadata(path)
                .expect("no metadata")
                .permissions()
                .mode()
        };
        assert_eq!(mode(&key.private_path) & 0o777, 0o600);
        assert_eq!(mode(&root.join("keys")) & 0o777, 0o700);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn comments_must_be_one_line() {
        let root = folder("comment");
        let path = root.join("hoplix_demo_ed25519");
        assert!(generate_key(&path, "demo\nother", None, false).is_err());
        assert!(existing_key_files(&path).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn paths_and_names_are_derived() {
        let private = Path::new("keys").join("hoplix_demo_ed25519");
        let public = public_key_path(&private);
        assert_eq!(public, Path::new("keys").join("hoplix_demo_ed25519.pub"));
        assert_eq!(private_key_path(&public), Some(private));
        assert_eq!(private_key_path(Path::new("demo.txt")), None);
        assert_eq!(key_file_name("Demo Web"), "hoplix_demo_web_ed25519");
        assert_eq!(
            key_file_name("files.example.test"),
            "hoplix_files_example_test_ed25519"
        );
        assert_eq!(key_file_name("  ** "), "hoplix_ed25519");
    }

    // Authorized keys

    fn sample_key() -> AuthorizedKey {
        parse_public_key(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHU/GhR6ItL/8M2jwMIlw1i5dOL4nQC3kbAm1wk9KY9q demo@files\n",
        )
        .expect("parsing failed")
    }

    #[test]
    fn additions_skip_present_keys_and_keep_other_lines() {
        let key = sample_key();
        assert_eq!(addition("", &key), Some(format!("{}\n", key.line)));
        assert_eq!(
            addition("ssh-rsa AAAAB3 other", &key),
            Some(format!("\n{}\n", key.line))
        );
        let present = format!(
            "# keys\nfrom=\"10.0.0.1\" {} {} renamed\n",
            key.algorithm, key.data
        );
        assert_eq!(addition(&present, &key), None);
        let commented = format!("# {}\n", key.line);
        assert!(addition(&commented, &key).is_some());
        assert!(parse_public_key("not a key").is_err());
        assert!(parse_public_key("").is_err());
    }

    #[test]
    fn installing_creates_the_folder_and_file() {
        let root = folder("install-new");
        let home = Home {
            root: root.clone(),
            append: true,
            failing_writes: AtomicUsize::new(0),
        };
        let key = sample_key();
        assert_eq!(
            block_on(install_public_key(&home, &key)).expect("installing failed"),
            KeyInstall::Added
        );
        let file = root.join(".ssh").join(AUTHORIZED_KEYS);
        assert_eq!(
            fs::read_to_string(&file).expect("reading failed"),
            format!("{}\n", key.line)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| {
                fs::metadata(path)
                    .expect("no metadata")
                    .permissions()
                    .mode()
            };
            assert_eq!(mode(&root.join(".ssh")) & 0o777, 0o700);
            assert_eq!(mode(&file) & 0o777, 0o600);
        }
        assert_eq!(
            block_on(install_public_key(&home, &key)).expect("installing failed"),
            KeyInstall::AlreadyPresent
        );
        assert_eq!(
            fs::read_to_string(&file).expect("reading failed"),
            format!("{}\n", key.line)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn installing_appends_or_rewrites_without_losing_lines() {
        for append in [true, false] {
            let root = folder(&format!("install-existing-{append}"));
            fs::create_dir_all(root.join(".ssh")).expect("creating failed");
            let file = root.join(".ssh").join(AUTHORIZED_KEYS);
            let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINvMother demo@other";
            fs::write(&file, other).expect("writing failed");
            let home = Home {
                root: root.clone(),
                append,
                failing_writes: AtomicUsize::new(0),
            };
            let key = sample_key();
            assert_eq!(
                block_on(install_public_key(&home, &key)).expect("installing failed"),
                KeyInstall::Added
            );
            assert_eq!(
                fs::read_to_string(&file).expect("reading failed"),
                format!("{other}\n{}\n", key.line)
            );
            assert!(!root.join(".ssh").join(AUTHORIZED_KEYS_BACKUP).exists());
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn a_failed_rewrite_keeps_a_copy_of_the_old_keys() {
        let root = folder("install-broken");
        fs::create_dir_all(root.join(".ssh")).expect("creating failed");
        let file = root.join(".ssh").join(AUTHORIZED_KEYS);
        let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINvMother demo@other\n";
        fs::write(&file, other).expect("writing failed");
        let home = Home {
            root: root.clone(),
            append: false,
            failing_writes: AtomicUsize::new(usize::MAX),
        };

        let error = block_on(install_public_key(&home, &sample_key())).expect_err("installed");

        let backup = root.join(".ssh").join(AUTHORIZED_KEYS_BACKUP);
        assert!(error.to_string().contains(&format!(
            "the previous contents are kept in {}",
            backup.display()
        )));
        assert_eq!(fs::read_to_string(&backup).expect("reading failed"), other);

        let cut_short = "ssh-ed25519 AAAAC3Nza";
        fs::write(&file, cut_short).expect("writing failed");
        let error = block_on(install_public_key(&home, &sample_key())).expect_err("installed");

        assert!(error.to_string().contains("from an earlier attempt"));
        assert_eq!(fs::read_to_string(&backup).expect("reading failed"), other);
        assert_eq!(
            fs::read_to_string(&file).expect("reading failed"),
            cut_short
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_restored_file_needs_no_backup() {
        let root = folder("install-restored");
        fs::create_dir_all(root.join(".ssh")).expect("creating failed");
        let file = root.join(".ssh").join(AUTHORIZED_KEYS);
        let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINvMother demo@other\n";
        fs::write(&file, other).expect("writing failed");
        let home = Home {
            root: root.clone(),
            append: false,
            failing_writes: AtomicUsize::new(1),
        };

        let error = block_on(install_public_key(&home, &sample_key())).expect_err("installed");

        assert!(!error.to_string().contains("previous contents are kept"));
        assert!(!root.join(".ssh").join(AUTHORIZED_KEYS_BACKUP).exists());
        assert_eq!(fs::read_to_string(&file).expect("reading failed"), other);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_in_place_of_the_folder_is_reported() {
        let root = folder("install-blocked");
        fs::write(root.join(".ssh"), "demo").expect("writing failed");
        let home = Home {
            root: root.clone(),
            append: true,
            failing_writes: AtomicUsize::new(0),
        };
        let error = block_on(install_public_key(&home, &sample_key())).expect_err("installed");
        assert_eq!(error.kind(), ErrorKind::NotADirectory);
        let _ = fs::remove_dir_all(root);
    }
}
