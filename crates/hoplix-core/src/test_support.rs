use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use crate::{BoxFuture, Entry, EntryKind, Error, ErrorKind, FileSystem, Reader, Result, Writer};

// Passwords

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn test_password() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let first = hasher.finish();
    hasher.write_u64(first);
    let second = hasher.finish();
    [first, second]
        .into_iter()
        .flat_map(u64::to_le_bytes)
        .flat_map(|byte| [byte >> 4, byte & 0x0f])
        .map(|nibble| char::from(b'a' + nibble))
        .collect()
}

// Directories

pub fn temporary_directory(area: &str, name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("hoplix-{area}-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating the test directory failed");
    directory
}

// Connections

pub fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binding failed");
    listener.local_addr().expect("no address").port()
}

// The system completes the TCP handshake for the backlog, but nothing ever answers.
pub fn silent_listener() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    (listener, port)
}

// Links

#[cfg(unix)]
pub fn link_folder(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("linking failed");
}

// Junctions need no special rights, unlike symbolic links.
#[cfg(windows)]
pub fn link_folder(target: &Path, link: &Path) {
    let status = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("starting mklink failed");
    assert!(status.success(), "mklink failed");
}

// File systems

// Folders map to None. Like Windows, a file system that ignores case keeps the existing spelling
// when a path names it in another one.
type Tree = Arc<Mutex<BTreeMap<String, Option<Vec<u8>>>>>;

#[derive(Debug, Default)]
pub struct CaseFileSystem {
    ignores_case: bool,
    entries: Tree,
    pub listings: AtomicUsize,
    pub looked_up: Mutex<Vec<String>>,
}

struct TreeWriter {
    entries: Tree,
    path: String,
}

impl CaseFileSystem {
    pub fn new(ignores_case: bool, files: &[(&str, &str)]) -> Self {
        let file_system = Self {
            ignores_case,
            ..Self::default()
        };
        for (path, content) in files {
            file_system.add_folders(path);
            file_system
                .tree()
                .insert((*path).to_string(), Some(content.as_bytes().to_vec()));
        }
        file_system
    }

    pub fn with_folder(self, path: &str) -> Self {
        self.add_folders(path);
        self.tree().insert(path.to_string(), None);
        self
    }

    pub fn contents(&self) -> Vec<(String, String)> {
        self.tree()
            .iter()
            .filter_map(|(path, content)| {
                let content = content.as_ref()?;
                Some((path.clone(), String::from_utf8_lossy(content).into_owned()))
            })
            .collect()
    }

    fn tree(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Option<Vec<u8>>>> {
        self.entries.lock().expect("poisoned")
    }

    fn add_folders(&self, path: &str) {
        let mut tree = self.tree();
        let mut folder = String::new();
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        for part in &parts[..parts.len().saturating_sub(1)] {
            folder = format!("{folder}/{part}");
            tree.entry(folder.clone()).or_insert(None);
        }
    }

    fn stored(&self, path: &str) -> String {
        if !self.ignores_case {
            return path.to_string();
        }
        let tree = self.tree();
        let mut stored = String::new();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            let candidate = format!("{stored}/{part}");
            stored = tree
                .keys()
                .find(|key| key.eq_ignore_ascii_case(&candidate))
                .cloned()
                .unwrap_or(candidate);
        }
        stored
    }

    fn found(&self, path: &str) -> Result<(String, Option<Vec<u8>>)> {
        let stored = self.stored(path);
        let entry = self.tree().get(&stored).cloned();
        entry
            .map(|content| (stored, content))
            .ok_or_else(|| Error::new(ErrorKind::NotFound, path))
    }
}

impl tokio::io::AsyncWrite for TreeWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if let Some(Some(content)) = self.entries.lock().expect("poisoned").get_mut(&self.path) {
            content.extend_from_slice(buffer);
        }
        Poll::Ready(Ok(buffer.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn entry(name: &str, content: Option<&Vec<u8>>) -> Entry {
    Entry {
        name: name.to_string(),
        kind: if content.is_some() {
            EntryKind::File
        } else {
            EntryKind::Directory
        },
        size: content.map(|content| content.len() as u64),
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

fn unsupported<T: Send + 'static>(path: &str) -> BoxFuture<'static, Result<T>> {
    let path = path.to_string();
    Box::pin(async move { Err(Error::new(ErrorKind::Other, path)) })
}

impl FileSystem for CaseFileSystem {
    fn home(&self) -> BoxFuture<'_, Result<String>> {
        Box::pin(async { Ok("/".to_string()) })
    }

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
        self.listings.fetch_add(1, Ordering::Relaxed);
        let result = self.found(path).and_then(|(stored, content)| {
            if content.is_some() {
                return Err(Error::new(ErrorKind::NotADirectory, path));
            }
            let prefix = format!("{stored}/");
            Ok(self
                .tree()
                .iter()
                .filter_map(|(key, content)| {
                    let name = key.strip_prefix(&prefix)?;
                    (!name.contains('/')).then(|| entry(name, content.as_ref()))
                })
                .collect())
        });
        Box::pin(async move { result })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
        self.looked_up
            .lock()
            .expect("poisoned")
            .push(path.to_string());
        let result = self
            .found(path)
            .map(|(_, content)| entry(self.file_name(path), content.as_ref()));
        Box::pin(async move { result })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        let result = match self.found(path) {
            Ok(_) => Err(Error::new(ErrorKind::AlreadyExists, path)),
            Err(_) => {
                let stored = self.stored(path);
                self.tree().insert(stored, None);
                Ok(())
            }
        };
        Box::pin(async move { result })
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        unsupported(path)
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        unsupported(path)
    }

    fn rename(&self, from: &str, _to: &str) -> BoxFuture<'_, Result<()>> {
        unsupported(from)
    }

    fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Reader>> {
        let result = self.found(path).and_then(|(_, content)| {
            let content = content.ok_or_else(|| Error::new(ErrorKind::NotFound, path))?;
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(content.len());
            let reader: Reader = Box::new(std::io::Cursor::new(content[start..].to_vec()));
            Ok(reader)
        });
        Box::pin(async move { result })
    }

    fn open_write(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Writer>> {
        let stored = self.stored(path);
        let length = usize::try_from(offset).unwrap_or(usize::MAX);
        let mut content = self
            .tree()
            .get(&stored)
            .cloned()
            .flatten()
            .unwrap_or_default();
        content.truncate(length);
        self.tree().insert(stored.clone(), Some(content));
        let writer: Writer = Box::new(TreeWriter {
            entries: Arc::clone(&self.entries),
            path: stored,
        });
        Box::pin(async move { Ok(writer) })
    }

    fn join(&self, base: &str, name: &str) -> String {
        format!("{}/{name}", base.trim_end_matches('/'))
    }

    fn parent(&self, path: &str) -> Option<String> {
        path.rsplit_once('/').map(|(parent, _)| parent.to_string())
    }
}
