mod keyring;
pub(crate) mod vault;

use std::path::{Path, PathBuf};

pub use keyring::Keyring;
pub use vault::{DEFAULT_ITERATIONS, VAULT_FILE, Vault};

use crate::{Error, ErrorKind, Result, remove_if_present};

// Constants

const SITE_PREFIX: &str = "site/";
const PROXY_PREFIX: &str = "proxy/";
const JUMP_PREFIX: &str = "jump/";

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

pub async fn move_to_keyring(vault: Vault, keyring: &Keyring) -> Result<Moved<()>> {
    let names = vault.names();
    for name in &names {
        if let Some(secret) = vault.get(name)? {
            keyring.set(name, &secret).await?;
        }
    }
    vault.destroy()?;
    Ok(Moved {
        target: (),
        leftovers: Vec::new(),
        missing: Vec::new(),
        unreadable: Vec::new(),
    })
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

    #[tokio::test]
    async fn unavailable_keyrings_still_allow_a_vault() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-unavailable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::in_memory();
        keyring.set("site/a", "alpha").await.expect("stored");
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
        assert_eq!(keyring.get("site/a").await.expect("read"), None);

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
        keyring.set("site/a", "alpha").await.expect("stored");
        // The vault refuses names with spaces, so moving fails after the first secret was saved.
        keyring.set("site/b c", "beta").await.expect("stored");
        let names = vec!["site/a".to_string(), "site/b c".to_string()];

        let created =
            create_vault_from_keyring(&keyring, directory.clone(), test_password(), &names).await;

        assert!(created.is_err());
        assert!(!Vault::exists(&directory));
        assert_eq!(SecretBackend::detect(&directory), SecretBackend::Keyring);
        for (name, secret) in [("site/a", "alpha"), ("site/b c", "beta")] {
            assert_eq!(
                keyring.get(name).await.expect("read").as_deref(),
                Some(secret)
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

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "writes to the system keyring"]
    async fn secrets_move_between_keyring_and_vault() {
        let directory = std::env::temp_dir().join(format!("hoplix-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let keyring = Keyring::with_service(&format!("Hoplix-test-{}", std::process::id()));
        keyring.set("site/a", "alpha").await.expect("stored");

        let vault =
            Vault::create_with_iterations(&directory, &test_password(), 1_000).expect("created");
        let names = vec!["site/a".to_string(), "site/missing".to_string()];
        let moved = move_to_vault(&keyring, vault, &names).await.expect("moved");
        assert!(moved.leftovers.is_empty());
        assert_eq!(keyring.get("site/a").await.expect("read"), None);
        assert_eq!(
            moved.target.get("site/a").expect("read").as_deref(),
            Some("alpha")
        );

        move_to_keyring(moved.target, &keyring)
            .await
            .expect("moved back");
        assert!(!Vault::exists(&directory));
        assert_eq!(
            keyring.get("site/a").await.expect("read").as_deref(),
            Some("alpha")
        );
        keyring.delete("site/a").await.expect("cleaned up");
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
