use std::path::{Path, PathBuf};
use std::sync::Arc;

use hoplix_core::{
    ConnectionOptions, ConnectionParams, ErrorKind, FileSystem, HostKeyTrust, LocalFileSystem,
    Result, TrustStore, connect_with, copy_file, remove_recursive,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// Constants

const SPECIAL: &str = "100% ü + & # ? ;=%41.txt";
const LARGE: usize = 20 * 1024 * 1024 + 123;
const PARTIAL: usize = 6 * 1024 * 1024 + 7;

// Types

pub struct Address {
    pub secure: bool,
    pub host: String,
    pub port: u16,
}

pub struct TempFolder(PathBuf);

// Setup

pub fn required(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| panic!("{name} is not set"))
}

pub fn address(url: &str) -> Address {
    let (scheme, rest) = url.split_once("://").expect("no scheme");
    let (host, port) = rest
        .trim_end_matches('/')
        .rsplit_once(':')
        .expect("no port");
    Address {
        secure: scheme == "https",
        host: host.to_string(),
        port: port.parse().expect("invalid port"),
    }
}

impl TempFolder {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("hoplix-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creating the temp folder failed");
        Self(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub async fn open(
    params: &ConnectionParams,
    options: &ConnectionOptions,
    folder: &TempFolder,
) -> Result<Arc<dyn FileSystem>> {
    let store = TrustStore::in_directory(folder.path());
    let trust = match connect_with(params, options, &store, None).await {
        Ok(file_system) => return Ok(file_system),
        Err(error) if error.kind() == ErrorKind::UntrustedCertificate => {
            HostKeyTrust::for_error(&error, false).expect("no trust")
        }
        Err(error) => return Err(error),
    };
    connect_with(params, options, &store, Some(trust)).await
}

// Content

pub fn pattern(length: usize) -> Vec<u8> {
    (0u32..)
        .flat_map(|number| number.wrapping_mul(2_654_435_761).to_le_bytes())
        .take(length)
        .collect()
}

pub async fn write(file_system: &dyn FileSystem, path: &str, content: &[u8]) {
    let mut writer = file_system
        .open_write(path, 0)
        .await
        .expect("opening for writing failed");
    writer.write_all(content).await.expect("writing failed");
    writer.shutdown().await.expect("closing failed");
}

pub async fn read(file_system: &dyn FileSystem, path: &str, offset: u64) -> Vec<u8> {
    let mut reader = file_system
        .open_read(path, offset)
        .await
        .expect("opening for reading failed");
    let mut content = Vec::new();
    reader
        .read_to_end(&mut content)
        .await
        .expect("reading failed");
    content
}

async fn names(file_system: &dyn FileSystem, path: &str) -> Vec<(String, bool, Option<u64>)> {
    let mut names: Vec<_> = file_system
        .list(path)
        .await
        .expect("listing failed")
        .into_iter()
        .map(|entry| (entry.name.clone(), entry.is_directory(), entry.size))
        .collect();
    names.sort();
    names
}

// Checks

pub async fn create_root(file_system: &dyn FileSystem, name: &str) -> String {
    let home = file_system.home().await.expect("home failed");
    let root = file_system.join(&home, &format!("hoplix-test {name} {}", std::process::id()));
    file_system
        .create_directory(&root)
        .await
        .expect("creating the test folder failed");
    root
}

pub async fn remove_root(file_system: &dyn FileSystem, root: &str) {
    remove_recursive(file_system, root)
        .await
        .expect("removing failed");
    let gone = file_system.metadata(root).await.expect_err("still there");
    assert_eq!(gone.kind(), ErrorKind::NotFound);
}

pub async fn check_operations(file_system: &dyn FileSystem, root: &str) {
    check_folders(file_system, root).await;
    check_content(file_system, root).await;
    check_renames(file_system, root).await;
    check_large_files(file_system, root).await;
}

async fn check_folders(file_system: &dyn FileSystem, root: &str) {
    let error = file_system
        .create_directory(root)
        .await
        .expect_err("created twice");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(names(file_system, root).await, []);

    let folder = file_system.join(root, "full folder");
    file_system
        .create_directory(&folder)
        .await
        .expect("creating failed");
    let file = file_system.join(&folder, "inner.txt");
    write(file_system, &file, b"inner").await;
    let error = file_system
        .remove_directory(&folder)
        .await
        .expect_err("removed a full folder");
    assert_eq!(error.kind(), ErrorKind::DirectoryNotEmpty);
    assert_eq!(read(file_system, &file, 0).await, b"inner");

    file_system
        .remove_file(&file)
        .await
        .expect("removing the file failed");
    assert_eq!(names(file_system, &folder).await, []);
    file_system
        .remove_directory(&folder)
        .await
        .expect("removing the folder failed");

    let missing = file_system.join(root, "missing");
    let error = file_system.list(&missing).await.expect_err("listed");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let error = file_system.metadata(&missing).await.expect_err("found");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let error = file_system.remove_file(&missing).await.expect_err("gone");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let Err(error) = file_system.open_read(&missing, 0).await else {
        panic!("opened a missing file");
    };
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

async fn check_content(file_system: &dyn FileSystem, root: &str) {
    let file = file_system.join(root, SPECIAL);
    write(file_system, &file, b"hello long world").await;
    write(file_system, &file, b"hello world").await;
    assert_eq!(read(file_system, &file, 0).await, b"hello world");
    assert_eq!(read(file_system, &file, 6).await, b"world");
    let metadata = file_system.metadata(&file).await.expect("metadata failed");
    assert_eq!(metadata.name, SPECIAL);
    assert_eq!(metadata.size, Some(11));
    assert!(!metadata.is_directory());
    assert!(metadata.modified.is_some());
    let error = file_system.list(&file).await.expect_err("listed a file");
    assert_eq!(error.kind(), ErrorKind::NotADirectory);

    let empty = file_system.join(root, "empty");
    write(file_system, &empty, b"").await;
    assert_eq!(read(file_system, &empty, 0).await, b"");
    assert_eq!(
        names(file_system, root).await,
        [
            (SPECIAL.to_string(), false, Some(11)),
            ("empty".to_string(), false, Some(0)),
        ]
    );
    for path in [&file, &empty] {
        file_system
            .remove_file(path)
            .await
            .expect("removing failed");
    }
}

async fn check_renames(file_system: &dyn FileSystem, root: &str) {
    let folder = file_system.join(root, "old ü folder");
    let nested = file_system.join(&folder, "nested");
    for path in [&folder, &nested] {
        file_system
            .create_directory(path)
            .await
            .expect("creating failed");
    }
    let source = file_system.join(root, "source.txt");
    let other = file_system.join(root, "other.txt");
    write(file_system, &source, b"source").await;
    write(file_system, &other, b"other").await;
    let error = file_system
        .rename(&source, &other)
        .await
        .expect_err("replaced a file");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(read(file_system, &source, 0).await, b"source");
    assert_eq!(read(file_system, &other, 0).await, b"other");

    let moved = file_system.join(&nested, SPECIAL);
    file_system
        .rename(&source, &moved)
        .await
        .expect("moving a file failed");
    let renamed = file_system.join(root, "new & folder");
    file_system
        .rename(&folder, &renamed)
        .await
        .expect("renaming a folder failed");
    assert_eq!(
        names(file_system, root).await,
        [
            ("new & folder".to_string(), true, None),
            ("other.txt".to_string(), false, Some(5)),
        ]
    );
    let target = file_system.join(&file_system.join(&renamed, "nested"), SPECIAL);
    assert_eq!(read(file_system, &target, 0).await, b"source");
    remove_recursive(file_system, &renamed)
        .await
        .expect("removing a tree failed");
    file_system
        .remove_file(&other)
        .await
        .expect("removing failed");
}

async fn check_large_files(file_system: &dyn FileSystem, root: &str) {
    let content = pattern(LARGE);
    let folder = TempFolder::new(&format!(
        "large-{}",
        root.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
    ));
    let upload = folder.path().join("upload.bin");
    let download = folder.path().join("download.bin");
    std::fs::write(&upload, &content).expect("writing failed");
    std::fs::write(&download, &content[..PARTIAL]).expect("writing failed");
    let remote = file_system.join(root, "large.bin");
    let copied = copy_file(
        &LocalFileSystem,
        &upload.to_string_lossy(),
        file_system,
        &remote,
        false,
    )
    .await
    .expect("uploading failed");
    assert_eq!(copied, LARGE as u64);
    let copied = copy_file(
        file_system,
        &remote,
        &LocalFileSystem,
        &download.to_string_lossy(),
        true,
    )
    .await
    .expect("resuming the download failed");
    assert_eq!(copied, (LARGE - PARTIAL) as u64);
    assert!(std::fs::read(&download).expect("reading failed") == content);
    assert!(read(file_system, &remote, 0).await == content);
    file_system
        .remove_file(&remote)
        .await
        .expect("removing failed");
}
