mod common;
#[path = "common/files.rs"]
mod files;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hoplix_core::{
    Authentication, ConnectionOptions, ConnectionParams, ErrorKind, HostAddress, HostKeyTrust,
    Protocol, TrustStore, connect_with,
};
use tokio::io::AsyncWriteExt;

use common::test_password;
use files::{
    Address, TempFolder, address, check_operations, create_root, open, pattern, read, remove_root,
    required, write,
};

// Constants

const CHUNKED: usize = 3 * 1024 * 1024 + 11;

// Setup

fn params(address: &Address, username: String, password: String) -> ConnectionParams {
    ConnectionParams {
        protocol: if address.secure {
            Protocol::WebDavs
        } else {
            Protocol::WebDav
        },
        host: address.host.clone(),
        port: address.port,
        username,
        authentication: Authentication::Password(password),
    }
}

fn options(base_path: &str) -> ConnectionOptions {
    ConnectionOptions {
        base_path: base_path.to_string(),
        ..ConnectionOptions::default()
    }
}

fn apache(secure: bool) -> ConnectionParams {
    let port = if secure {
        "HOPLIX_TEST_DAVS_PORT"
    } else {
        "HOPLIX_TEST_DAV_PORT"
    };
    let address = Address {
        secure,
        host: required("HOPLIX_TEST_DAV_HOST"),
        port: required(port).parse().expect("invalid port"),
    };
    params(
        &address,
        required("HOPLIX_TEST_DAV_USER"),
        required("HOPLIX_TEST_DAV_PASSWORD"),
    )
}

fn nextcloud(prefix: &str, url: &str) -> (ConnectionParams, ConnectionOptions) {
    let username = required(&format!("{prefix}_DEMO_USER"));
    let options = options(&format!("/remote.php/dav/files/{username}"));
    let address = address(&required(&format!("{prefix}_{url}_URL")));
    let password = required(&format!("{prefix}_DEMO_APP_PASSWORD"));
    (params(&address, username, password), options)
}

async fn check_server(
    name: &str,
    params: &ConnectionParams,
    options: &ConnectionOptions,
    keeps_modified: bool,
) {
    let folder = TempFolder::new(name);
    let file_system = open(params, options, &folder)
        .await
        .expect("connecting failed");
    let file_system = file_system.as_ref();
    assert_eq!(file_system.can_set_modified(), keeps_modified);
    let root = create_root(file_system, name).await;
    check_operations(file_system, &root).await;

    let file = file_system.join(&root, "chunked.bin");
    let content = pattern(CHUNKED);
    write(file_system, &file, &content).await;
    assert!(read(file_system, &file, 0).await == content);
    let end = u64::try_from(CHUNKED).expect("too large");
    assert_eq!(read(file_system, &file, end).await, b"");
    let Err(error) = file_system.open_write(&file, 5).await else {
        panic!("resumed an upload");
    };
    assert_eq!(error.kind(), ErrorKind::Unsupported);

    let first = UNIX_EPOCH + Duration::from_secs(1_773_579_600);
    let second = first + Duration::from_secs(86_400);
    let stamped = file_system.join(&root, "stamped.txt");
    let mut writer = file_system
        .open_write_sized(&stamped, 0, 5, Some(first))
        .await
        .expect("opening failed");
    writer.write_all(b"stamp").await.expect("writing failed");
    writer.shutdown().await.expect("closing failed");
    let modified = || async {
        file_system
            .metadata(&stamped)
            .await
            .expect("metadata failed")
            .modified
    };
    if keeps_modified {
        assert_eq!(modified().await, Some(first));
        for time in [first, second] {
            file_system
                .set_modified(&stamped, time)
                .await
                .expect("setting the time failed");
            assert_eq!(modified().await, Some(time));
        }
    } else {
        let error = file_system
            .set_modified(&stamped, first)
            .await
            .expect_err("the time was set");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert!(
            modified()
                .await
                .is_some_and(|time: SystemTime| time > second)
        );
    }

    let file_base = ConnectionOptions {
        base_path: format!("{}{stamped}", options.base_path),
        ..options.clone()
    };
    let error = open(params, &file_base, &folder)
        .await
        .expect_err("opened a file as a folder");
    assert_eq!(error.kind(), ErrorKind::NotADirectory);

    remove_root(file_system, &root).await;
    file_system.close().await;
}

// Apache

#[tokio::test]
#[ignore = "needs an Apache WebDAV server, see HOPLIX_TEST_DAV_* variables"]
async fn apache_works_with_digest_and_basic_over_http_and_https() {
    for (name, variable) in [
        ("digest", "HOPLIX_TEST_DAV_DIGEST_PATH"),
        ("basic", "HOPLIX_TEST_DAV_BASIC_PATH"),
    ] {
        let options = options(&required(variable));
        for secure in [false, true] {
            let name = format!("dav-{name}-{secure}");
            check_server(&name, &apache(secure), &options, false).await;
        }
    }
}

#[tokio::test]
#[ignore = "needs an Apache WebDAV server, see HOPLIX_TEST_DAV_* variables"]
async fn wrong_passwords_and_missing_folders_are_rejected() {
    let folder = TempFolder::new("dav-rejected");
    let store = TrustStore::in_directory(folder.path());
    for variable in ["HOPLIX_TEST_DAV_DIGEST_PATH", "HOPLIX_TEST_DAV_BASIC_PATH"] {
        let base = required(variable);
        let mut params = apache(false);
        let missing = options(&format!("{base}/missing"));
        let error = connect_with(&params, &missing, &store, None)
            .await
            .expect_err("opened a missing folder");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        params.authentication = Authentication::Password(test_password());
        let error = connect_with(&params, &options(&base), &store, None)
            .await
            .expect_err("signed in with a wrong password");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
    }
}

#[tokio::test]
#[ignore = "needs an Apache WebDAV server, see HOPLIX_TEST_DAV_* variables"]
async fn self_signed_certificates_are_confirmed_and_remembered() {
    let folder = TempFolder::new("dav-certificates");
    let store = TrustStore::in_directory(folder.path());
    let params = apache(true);
    let options = options(&required("HOPLIX_TEST_DAV_DIGEST_PATH"));
    let error = connect_with(&params, &options, &store, None)
        .await
        .expect_err("untrusted certificate accepted");
    assert_eq!(error.kind(), ErrorKind::UntrustedCertificate);
    assert_eq!(error.detail(), required("HOPLIX_TEST_TLS_FINGERPRINT"));
    let always = HostKeyTrust::for_error(&error, true).expect("no trust");
    assert_eq!(always.address, HostAddress::new(&params.host, params.port));

    let wrong = HostKeyTrust {
        fingerprint: "SHA256:00".to_string(),
        ..always.clone()
    };
    let error = connect_with(&params, &options, &store, Some(wrong))
        .await
        .expect_err("wrong fingerprint accepted");
    assert_eq!(error.kind(), ErrorKind::UntrustedCertificate);
    for trust in [Some(always), None] {
        connect_with(&params, &options, &store, trust)
            .await
            .expect("trusted certificate refused")
            .close()
            .await;
    }

    std::fs::write(
        &store.certificates,
        format!("{}:{} SHA256:00\n", params.host, params.port),
    )
    .expect("writing failed");
    let error = connect_with(&params, &options, &store, None)
        .await
        .expect_err("changed certificate accepted");
    assert_eq!(error.kind(), ErrorKind::CertificateChanged);
}

// Nextcloud

#[tokio::test]
#[ignore = "needs Nextcloud with Apache, see NEXTCLOUD_* variables"]
async fn nextcloud_with_apache_works_over_http_and_https() {
    for url in ["HTTP", "HTTPS"] {
        let (params, options) = nextcloud("NEXTCLOUD", url);
        check_server(&format!("nc-apache-{url}"), &params, &options, true).await;
    }
}

#[tokio::test]
#[ignore = "needs Nextcloud with nginx, see NEXTCLOUD_NGINX_* variables"]
async fn nextcloud_with_nginx_works_over_http_and_https() {
    for url in ["HTTP", "HTTPS"] {
        let (params, options) = nextcloud("NEXTCLOUD_NGINX", url);
        check_server(&format!("nc-nginx-{url}"), &params, &options, true).await;
    }
}
