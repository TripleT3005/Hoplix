mod keyring;
pub(crate) mod vault;

use std::path::{Path, PathBuf};

pub use keyring::Keyring;
pub use vault::{DEFAULT_ITERATIONS, VAULT_FILE, Vault};

use crate::storage::read_if_present;
use crate::{Error, ErrorKind, Result, SETTINGS_FILE, key_value, remove_if_present};

// Constants

const SITE_PREFIX: &str = "site/";
const PROXY_PREFIX: &str = "proxy/";
const JUMP_PREFIX: &str = "jump/";
const MOVE_ATTEMPTS: usize = 3;
/// The setting in which the app remembers that a portable copy keeps its passwords in the keyring.
pub const PORTABLE_KEYRING_SETTING: &str = "portable_keyring";

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecretBackend {
    #[default]
    Keyring,
    Vault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SecretSlot {
    Site,
    Proxy,
    Jump(usize),
}

#[derive(Debug, Clone)]
pub struct Moved<T> {
    pub target: T,
    pub leftovers: Vec<String>,
    pub missing: Vec<String>,
    pub unreadable: Vec<String>,
}

// Backends

impl SecretBackend {
    pub const ALL: [Self; 2] = [Self::Keyring, Self::Vault];

    pub fn detect(directory: &Path) -> Self {
        if Vault::exists(directory) {
            Self::Vault
        } else {
            Self::Keyring
        }
    }

    /// Where saved passwords go: an existing vault always wins. In portable mode the vault is the
    /// default, because entries in the keyring would stay on the computer, unless the keyring was
    /// chosen for this portable copy.
    pub fn preferred(directory: &Path, portable: bool, portable_keyring: bool) -> Self {
        if Vault::exists(directory) || (portable && !portable_keyring) {
            Self::Vault
        } else {
            Self::Keyring
        }
    }

    /// Like `preferred`, with the choice for portable mode read from the settings of the app.
    pub fn configured(directory: &Path, portable: bool) -> Self {
        Self::preferred(directory, portable, portable_keyring_chosen(directory))
    }
}

fn portable_keyring_chosen(directory: &Path) -> bool {
    let Ok(Some(text)) = read_if_present(&directory.join(SETTINGS_FILE)) else {
        return false;
    };
    key_value::parse(&text)
        .into_iter()
        .rev()
        .find(|(key, _)| key == PORTABLE_KEYRING_SETTING)
        .is_some_and(|(_, value)| value.parse() == Ok(true))
}

// Names

pub fn secret_name(site_id: &str) -> String {
    SecretSlot::Site.name(site_id)
}

pub fn proxy_secret_name(site_id: &str) -> String {
    SecretSlot::Proxy.name(site_id)
}

pub fn jump_secret_name(site_id: &str, hop: usize) -> String {
    SecretSlot::Jump(hop).name(site_id)
}

pub fn site_id_of(name: &str) -> Option<&str> {
    SecretSlot::parse(name).map(|(site_id, _)| site_id)
}

impl SecretSlot {
    pub fn name(self, site_id: &str) -> String {
        match self {
            Self::Site => format!("{SITE_PREFIX}{site_id}"),
            Self::Proxy => format!("{PROXY_PREFIX}{site_id}"),
            Self::Jump(hop) => format!("{JUMP_PREFIX}{site_id}/{hop}"),
        }
    }

    pub fn parse(name: &str) -> Option<(&str, Self)> {
        if let Some(site_id) = name.strip_prefix(SITE_PREFIX) {
            return Some((site_id, Self::Site));
        }
        if let Some(site_id) = name.strip_prefix(PROXY_PREFIX) {
            return Some((site_id, Self::Proxy));
        }
        name.strip_prefix(JUMP_PREFIX)
            .and_then(|rest| rest.rsplit_once('/'))
            .and_then(|(site_id, hop)| Some((site_id, Self::Jump(hop.parse().ok()?))))
    }

    pub fn key(self) -> String {
        match self {
            Self::Site => "site".to_string(),
            Self::Proxy => "proxy".to_string(),
            Self::Jump(hop) => format!("jump/{hop}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "site" => Some(Self::Site),
            "proxy" => Some(Self::Proxy),
            _ => key
                .strip_prefix("jump/")
                .and_then(|hop| hop.parse().ok())
                .map(Self::Jump),
        }
    }
}

// Vault access

pub(crate) async fn create_vault(directory: PathBuf, password: String) -> Result<Vault> {
    tokio::task::spawn_blocking(move || Vault::create(&directory, &password))
        .await
        .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))?
}

pub async fn unlock_vault(directory: PathBuf, password: String) -> Result<Vault> {
    tokio::task::spawn_blocking(move || Vault::unlock(&directory, &password))
        .await
        .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))?
}

pub async fn change_master_password(mut vault: Vault, password: String) -> Result<Vault> {
    tokio::task::spawn_blocking(move || vault.change_password(&password).map(|()| vault))
        .await
        .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))?
}

// Moving secrets

pub(crate) async fn move_to_vault(
    keyring: &Keyring,
    mut vault: Vault,
    names: &[String],
) -> Result<Moved<Vault>> {
    let mut moved = Vec::new();
    let mut missing = Vec::new();
    let mut unreadable = Vec::new();
    for name in names {
        match keyring.get(name).await {
            Ok(Some(secret)) => {
                vault.set(name, &secret)?;
                moved.push(name.clone());
            }
            Ok(None) => missing.push(name.clone()),
            Err(_) => unreadable.push(name.clone()),
        }
    }
    let mut leftovers = Vec::new();
    for name in moved {
        if keyring.delete(&name).await.is_err() {
            leftovers.push(name);
        }
    }
    Ok(Moved {
        target: vault,
        leftovers,
        missing,
        unreadable,
    })
}

/// Creates the vault and moves the named secrets into it. If moving fails, the new vault file is
/// removed again, so the keyring stays in use and a second attempt creates the vault anew.
pub async fn create_vault_from_keyring(
    keyring: &Keyring,
    directory: PathBuf,
    password: String,
    names: &[String],
) -> Result<Moved<Vault>> {
    let path = Vault::path_in(&directory);
    let vault = create_vault(directory, password).await?;
    move_to_vault(keyring, vault, names).await.inspect_err(|_| {
        // No secret has left the keyring yet, so removing the vault loses nothing.
        let _ = remove_if_present(&path);
    })
}

/// Copies all secrets of the vault into the keyring and removes the vault. Secrets that another
/// program or window saves meanwhile are moved as well; if the vault is already gone, whoever
/// removed it has moved the secrets.
pub async fn move_to_keyring(mut vault: Vault, keyring: &Keyring) -> Result<Moved<()>> {
    for _ in 0..MOVE_ATTEMPTS {
        if vault.reload()? {
            for name in vault.names() {
                if let Some(secret) = vault.get(&name)? {
                    keyring.set(&name, &secret).await?;
                }
            }
        }
        if vault.remove_if_unchanged()? {
            return Ok(Moved {
                target: (),
                leftovers: Vec::new(),
                missing: Vec::new(),
                unreadable: Vec::new(),
            });
        }
    }
    Err(Error::new(
        ErrorKind::Other,
        "the saved passwords kept changing while they were moved",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_password;

    #[test]
    fn names_link_secrets_to_sites() {
        assert_eq!(secret_name("abc123"), "site/abc123");
        assert_eq!(site_id_of("site/abc123"), Some("abc123"));
        assert_eq!(site_id_of("other"), None);
    }

    #[test]
    fn proxy_and_jump_secrets_belong_to_their_site() {
        assert_eq!(proxy_secret_name("abc123"), "proxy/abc123");
        assert_eq!(jump_secret_name("abc123", 0), "jump/abc123/0");
        assert_eq!(site_id_of(&proxy_secret_name("abc123")), Some("abc123"));
        assert_eq!(site_id_of(&jump_secret_name("abc123", 1)), Some("abc123"));
        assert_eq!(site_id_of("jump/abc123"), None);
        assert_eq!(site_id_of("jump/abc123/x"), None);
        assert_eq!(
            SecretSlot::parse("jump/abc123/0"),
            Some(("abc123", SecretSlot::Jump(0)))
        );
        for slot in [SecretSlot::Site, SecretSlot::Proxy, SecretSlot::Jump(2)] {
            assert_eq!(SecretSlot::from_key(&slot.key()), Some(slot));
            assert_eq!(SecretSlot::parse(&slot.name("s1")), Some(("s1", slot)));
        }
        assert_eq!(SecretSlot::from_key("jump/x"), None);
    }

    #[test]
    fn the_backend_follows_the_vault_file() {
        let directory = std::env::temp_dir().join(format!("hoplix-backend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        assert_eq!(SecretBackend::detect(&directory), SecretBackend::Keyring);
        Vault::create_with_iterations(&directory, &test_password(), 1_000).expect("created");
        assert_eq!(SecretBackend::detect(&directory), SecretBackend::Vault);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn portable_copies_keep_passwords_off_the_computer() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-preferred-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        for (portable, keyring, expected) in [
            (false, false, SecretBackend::Keyring),
            (false, true, SecretBackend::Keyring),
            (true, false, SecretBackend::Vault),
            (true, true, SecretBackend::Keyring),
        ] {
            assert_eq!(
                SecretBackend::preferred(&directory, portable, keyring),
                expected,
                "portable {portable}, keyring {keyring}"
            );
        }
        assert_eq!(
            SecretBackend::configured(&directory, true),
            SecretBackend::Vault
        );
        assert_eq!(
            SecretBackend::configured(&directory, false),
            SecretBackend::Keyring
        );

        let settings = directory.join(SETTINGS_FILE);
        for (text, expected) in [
            ("portable_keyring = true\n", SecretBackend::Keyring),
            (
                "portable_keyring = true\nportable_keyring = false\n",
                SecretBackend::Vault,
            ),
            ("portable_keyring = yes\n", SecretBackend::Vault),
        ] {
            std::fs::write(&settings, text).expect("writing failed");
            assert_eq!(
                SecretBackend::configured(&directory, true),
                expected,
                "{text}"
            );
        }
        std::fs::write(&settings, [0xff]).expect("writing failed");
        assert_eq!(
            SecretBackend::configured(&directory, true),
            SecretBackend::Vault
        );

        Vault::create_with_iterations(&directory, &test_password(), 1_000).expect("created");
        std::fs::write(&settings, "portable_keyring = true\n").expect("writing failed");
        for portable in [false, true] {
            assert_eq!(
                SecretBackend::configured(&directory, portable),
                SecretBackend::Vault
            );
        }
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn unavailable_keyrings_still_allow_a_vault() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-unavailable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::in_memory();
        keyring
            .set("site/a", &test_password())
            .await
            .expect("stored");
        let vault =
            Vault::create_with_iterations(&directory, &test_password(), 1_000).expect("created");
        let names = vec!["site/a".to_string(), "site/missing".to_string()];

        keyring.set_available(false);
        let moved = move_to_vault(&keyring, vault, &names).await.expect("moved");
        assert_eq!(moved.unreadable, names);
        assert!(moved.missing.is_empty());
        assert!(moved.leftovers.is_empty());
        assert!(moved.target.names().is_empty());

        keyring.set_available(true);
        let moved = move_to_vault(&keyring, moved.target, &names)
            .await
            .expect("moved");
        assert!(moved.unreadable.is_empty());
        assert_eq!(moved.missing, ["site/missing"]);
        assert_eq!(moved.target.names(), ["site/a"]);
        assert!(
            keyring.get("site/a").await.expect("read").is_none(),
            "the moved secret is still in the keyring"
        );

        keyring.set_available(false);
        assert_eq!(
            move_to_keyring(moved.target, &keyring)
                .await
                .map(|_| ())
                .map_err(|error| error.kind()),
            Err(ErrorKind::SecretStorage)
        );
        assert!(Vault::exists(&directory));
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn a_failed_move_removes_the_new_vault() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-failed-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::in_memory();
        let first_secret = test_password();
        let second_secret = test_password();
        keyring.set("site/a", &first_secret).await.expect("stored");
        // The vault refuses names with spaces, so moving fails after the first secret was saved.
        keyring
            .set("site/b c", &second_secret)
            .await
            .expect("stored");
        let names = vec!["site/a".to_string(), "site/b c".to_string()];

        let created =
            create_vault_from_keyring(&keyring, directory.clone(), test_password(), &names).await;

        assert!(created.is_err());
        assert!(!Vault::exists(&directory));
        assert_eq!(SecretBackend::detect(&directory), SecretBackend::Keyring);
        for (name, secret) in [("site/a", &first_secret), ("site/b c", &second_secret)] {
            assert!(
                keyring.get(name).await.expect("read").as_ref() == Some(secret),
                "the keyring lost {name}"
            );
        }

        let names = vec!["site/a".to_string()];
        let moved = create_vault_from_keyring(&keyring, directory.clone(), test_password(), &names)
            .await
            .expect("created");
        assert_eq!(moved.target.names(), ["site/a"]);
        assert!(Vault::exists(&directory));
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn moving_to_the_keyring_takes_secrets_saved_meanwhile() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-move-meanwhile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::in_memory();
        let master = test_password();
        let first_secret = test_password();
        let second_secret = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        vault.set("site/a", &first_secret).expect("stored");
        let mut other = Vault::unlock(&directory, &master).expect("unlocked");
        other.set("site/b", &second_secret).expect("stored");

        move_to_keyring(vault, &keyring).await.expect("moved");
        assert!(!Vault::exists(&directory));
        for (name, secret) in [("site/a", &first_secret), ("site/b", &second_secret)] {
            assert!(
                keyring.get(name).await.expect("read").as_ref() == Some(secret),
                "the keyring did not get {name}"
            );
        }

        // A second window with the old vault finds it moved and leaves the keyring alone.
        keyring.delete("site/b").await.expect("deleted");
        move_to_keyring(other, &keyring)
            .await
            .expect("already moved");
        assert!(
            keyring.get("site/b").await.expect("read").is_none(),
            "the old vault was moved again"
        );
        assert!(!Vault::exists(&directory));
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "writes to the system keyring"]
    async fn secrets_move_between_keyring_and_vault() {
        let directory = std::env::temp_dir().join(format!("hoplix-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::with_service(&format!("Hoplix-test-{}", std::process::id()));
        let secret = test_password();
        keyring.set("site/a", &secret).await.expect("stored");

        let vault =
            Vault::create_with_iterations(&directory, &test_password(), 1_000).expect("created");
        let names = vec!["site/a".to_string(), "site/missing".to_string()];
        let moved = move_to_vault(&keyring, vault, &names).await.expect("moved");
        assert!(moved.leftovers.is_empty());
        assert!(
            keyring.get("site/a").await.expect("read").is_none(),
            "the moved secret is still in the keyring"
        );
        assert!(
            moved.target.get("site/a").expect("read").as_ref() == Some(&secret),
            "the vault lost the moved secret"
        );

        move_to_keyring(moved.target, &keyring)
            .await
            .expect("moved back");
        assert!(!Vault::exists(&directory));
        assert!(
            keyring.get("site/a").await.expect("read").as_ref() == Some(&secret),
            "the keyring lost the moved secret"
        );
        keyring.delete("site/a").await.expect("cleaned up");
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
