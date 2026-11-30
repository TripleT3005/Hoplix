mod common;
#[path = "common/files.rs"]
mod files;

use hoplix_core::{
    Authentication, ConnectionOptions, ConnectionParams, ErrorKind, FileSystem, HashAlgorithm,
    Hasher, Protocol, S3Options, TrustStore, connect_with,
};
use tokio::io::AsyncWriteExt;

use common::test_password;
use files::{
    TempFolder, address, check_operations, create_root, open, pattern, read, remove_root, required,
    write,
};

// Constants

const MOTO: &str = "HOPLIX_TEST_S3";
const GARAGE: &str = "HOPLIX_S3";
const RESUMED: usize = 14 * 1024 * 1024 + 5;

// Setup

fn setup(prefix: &str) -> (ConnectionParams, ConnectionOptions) {
    let variable = |name: &str| required(&format!("{prefix}_{name}"));
    let address = address(&variable("ENDPOINT"));
    let params = ConnectionParams {
        protocol: Protocol::S3,
        host: address.host,
        port: address.port,
        username: variable("ACCESS_KEY"),
        authentication: Authentication::Password(variable("SECRET")),
    };
    let options = ConnectionOptions {
        s3: S3Options {
            bucket: variable("BUCKET"),
            region: variable("REGION"),
            path_style: true,
            plain_http: !address.secure,
            session_token: None,
        },
        ..ConnectionOptions::default()
    };
    (params, options)
}

async fn check_server(name: &str, prefix: &str) {
    let folder = TempFolder::new(name);
    let (params, options) = setup(prefix);
    let file_system = open(&params, &options, &folder)
        .await
        .expect("connecting failed");
    let file_system = file_system.as_ref();
    let root = create_root(file_system, name).await;
    check_operations(file_system, &root).await;
    check_resumed_uploads(file_system, &root).await;
    check_checksums(file_system, &root).await;
    remove_root(file_system, &root).await;
    file_system.close().await;
}

async fn check_resumed_uploads(file_system: &dyn FileSystem, root: &str) {
    let content = pattern(RESUMED);
    for offset in [5, 6 * 1024 * 1024 + 3] {
        let file = file_system.join(root, &format!("resumed {offset}.bin"));
        write(file_system, &file, &content[..offset]).await;
        let mut writer = file_system
            .open_write(&file, u64::try_from(offset).expect("too large"))
            .await
            .expect("resuming failed");
        writer
            .write_all(&content[offset..])
            .await
            .expect("writing failed");
        writer.shutdown().await.expect("closing failed");
        assert!(read(file_system, &file, 0).await == content);
    }
}

async fn check_checksums(file_system: &dyn FileSystem, root: &str) {
    let file = file_system.join(root, "checked.txt");
    write(file_system, &file, b"checksum").await;
    assert_eq!(
        file_system.checksum_algorithms().await,
        [HashAlgorithm::Md5]
    );
    let mut hasher = Hasher::new(HashAlgorithm::Md5);
    hasher.update(b"checksum");
    assert_eq!(
        file_system
            .checksum(&file, HashAlgorithm::Md5)
            .await
            .expect("the checksum failed"),
        hasher.finish()
    );
}

// Servers

#[tokio::test]
#[ignore = "needs an S3 server such as moto, see HOPLIX_TEST_S3_* variables"]
async fn moto_works() {
    check_server("moto", MOTO).await;
}

#[tokio::test]
#[ignore = "needs an S3 server that checks signatures such as Garage, see HOPLIX_S3_* variables"]
async fn garage_works() {
    check_server("garage", GARAGE).await;
}

#[tokio::test]
#[ignore = "needs an S3 server that checks signatures such as Garage, see HOPLIX_S3_* variables"]
async fn wrong_secrets_and_missing_buckets_are_rejected() {
    let folder = TempFolder::new("s3-rejected");
    let store = TrustStore::in_directory(folder.path());
    let (mut params, mut options) = setup(GARAGE);
    let bucket = std::mem::replace(&mut options.s3.bucket, "hoplix-missing".to_string());
    let error = connect_with(&params, &options, &store, None)
        .await
        .expect_err("opened a missing bucket");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    options.s3.bucket = bucket;
    params.authentication = Authentication::Password(test_password());
    let error = connect_with(&params, &options, &store, None)
        .await
        .expect_err("signed in with a wrong secret");
    assert!(
        matches!(
            error.kind(),
            ErrorKind::AuthenticationFailed | ErrorKind::PermissionDenied
        ),
        "{:?}",
        error.kind()
    );
}
