mod common;

use std::path::PathBuf;
use std::sync::Arc;

use hoplix_core::{
    AUTHORIZED_KEYS, Authentication, AuthorizedKey, ConnectionParams, ErrorKind, FileSystem,
    HostKeyTrust, KeyInstall, Protocol, Result, SSH_FOLDER, TrustStore, connect, generate_key,
    install_public_key, read_public_key,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use common::test_password;

// Constants

static SERVER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// Setup

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn params(protocol: Protocol, authentication: Authentication) -> ConnectionParams {
    ConnectionParams {
        protocol,
        host: variable("HOPLIX_TEST_SFTP_HOST").expect("HOPLIX_TEST_SFTP_HOST is not set"),
        port: variable("HOPLIX_TEST_SFTP_PORT")
            .map_or(22, |port| port.parse().expect("invalid port")),
        username: variable("HOPLIX_TEST_SFTP_USER").expect("HOPLIX_TEST_SFTP_USER is not set"),
        authentication,
    }
}

fn password() -> Authentication {
    Authentication::Password(
        variable("HOPLIX_TEST_SFTP_PASSWORD").expect("HOPLIX_TEST_SFTP_PASSWORD is not set"),
    )
}

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("hoplix-keys-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("creating the test folder failed");
    path
}

async fn open(params: &ConnectionParams, trust_store: &TrustStore) -> Result<Arc<dyn FileSystem>> {
    match connect(params, trust_store, None).await {
        Err(error) if error.kind() == ErrorKind::UnknownHostKey => {
            let trust = HostKeyTrust::for_error(&error, true).expect("no trust");
            connect(params, trust_store, Some(trust)).await
        }
        other => other,
    }
}

async fn authorized_keys(file_system: &dyn FileSystem) -> (String, String) {
    let home = file_system.home().await.expect("no home folder");
    let path = file_system.join(&file_system.join(&home, SSH_FOLDER), AUTHORIZED_KEYS);
    let mut text = String::new();
    file_system
        .open_read(&path, 0)
        .await
        .expect("opening failed")
        .read_to_string(&mut text)
        .await
        .expect("reading failed");
    (path, text)
}

async fn remove_key(file_system: &dyn FileSystem, key: &AuthorizedKey) {
    let (path, text) = authorized_keys(file_system).await;
    let kept: String = text
        .lines()
        .filter(|line| !line.contains(&key.data))
        .map(|line| format!("{line}\n"))
        .collect();
    let mut writer = file_system
        .open_write(&path, 0)
        .await
        .expect("opening failed");
    writer
        .write_all(kept.as_bytes())
        .await
        .expect("writing failed");
    writer.shutdown().await.expect("closing failed");
}

async fn sign_in_with_key(params: &ConnectionParams, trust_store: &TrustStore) -> Result<()> {
    let by_key = open(params, trust_store).await?;
    let home = by_key.home().await?;
    let listed = by_key.list(&home).await;
    by_key.close().await;
    listed.map(drop)
}

async fn round_trip(protocol: Protocol, name: &str, passphrase: Option<String>) {
    let _server = SERVER.lock().await;
    let root = folder(name);
    let trust_store = TrustStore::in_directory(&root);
    let private_path = root.join("hoplix_demo_ed25519");
    let generated = generate_key(
        &private_path,
        "demo@hoplix-test",
        passphrase.as_deref(),
        false,
    )
    .expect("generating failed");
    let key = read_public_key(&generated.public_path).expect("reading the public key failed");

    let signed_in = open(&params(protocol, password()), &trust_store)
        .await
        .expect("signing in with the password failed");
    let (_, before) = authorized_keys(signed_in.as_ref()).await;
    assert_eq!(
        install_public_key(signed_in.as_ref(), &key)
            .await
            .expect("installing failed"),
        KeyInstall::Added
    );
    assert_eq!(
        install_public_key(signed_in.as_ref(), &key)
            .await
            .expect("installing again failed"),
        KeyInstall::AlreadyPresent
    );
    let (_, after) = authorized_keys(signed_in.as_ref()).await;
    assert!(after.starts_with(&before));

    let with_key = params(
        protocol,
        Authentication::KeyFile {
            path: private_path.clone(),
            passphrase,
        },
    );
    let outcome = sign_in_with_key(&with_key, &trust_store).await;
    remove_key(signed_in.as_ref(), &key).await;
    let (_, restored) = authorized_keys(signed_in.as_ref()).await;
    assert_eq!(restored, before);
    signed_in.close().await;
    let _ = std::fs::remove_dir_all(&root);
    if let Err(message) = outcome {
        panic!("signing in with the new key failed: {message}");
    }
}

// Tests

#[tokio::test]
#[ignore = "needs an SFTP server, see HOPLIX_TEST_SFTP_* variables"]
async fn generated_keys_sign_in_after_installing_over_sftp() {
    round_trip(Protocol::Sftp, "sftp-plain", None).await;
}

#[tokio::test]
#[ignore = "needs an SFTP server, see HOPLIX_TEST_SFTP_* variables"]
async fn encrypted_keys_sign_in_with_their_passphrase() {
    round_trip(Protocol::Sftp, "sftp-encrypted", Some(test_password())).await;
}

#[tokio::test]
#[ignore = "needs an SCP server, see HOPLIX_TEST_SFTP_* variables"]
async fn generated_keys_sign_in_after_installing_over_scp() {
    round_trip(Protocol::Scp, "scp-plain", None).await;
}
