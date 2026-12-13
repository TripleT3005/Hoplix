use std::borrow::Cow;
use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::time::SystemTime;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::keyboard_interactive::is_bidi_control;
use crate::{Entry, Error, ErrorKind, HashAlgorithm, Properties, Result};

// Types

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type Reader = Box<dyn AsyncRead + Send + Unpin>;
pub type Writer = Box<dyn AsyncWrite + Send + Unpin>;

// Interface

pub trait FileSystem: Debug + Send + Sync {
    fn label(&self) -> Option<String> {
        None
    }

    fn is_remote(&self) -> bool {
        self.label().is_some()
    }

    fn url(&self, _path: &str) -> Option<String> {
        None
    }

    /// A key that two paths share exactly when they reach the same file or folder, also through
    /// links or another spelling of the path; `None` where that cannot be told. On a server the
    /// key is the address, so two connections to the same server find the same file.
    fn file_key(&self, path: &str) -> BoxFuture<'_, Option<String>> {
        let key = self.url(&normal_server_path(path));
        Box::pin(async move { key })
    }

    fn root_name(&self) -> Option<String> {
        let label = self.label()?;
        let host = label
            .rsplit_once('@')
            .map_or(label.as_str(), |(_, host)| host)
            .trim();
        (!host.is_empty()).then(|| host.to_string())
    }

    fn home(&self) -> BoxFuture<'_, Result<String>>;

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>>;

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>>;

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>>;

    /// Creates the folder unless it exists; `true` means it was created.
    fn ensure_directory(&self, path: &str) -> BoxFuture<'_, Result<bool>> {
        let path = path.to_string();
        Box::pin(async move {
            match self.create_directory(&path).await {
                Ok(()) => Ok(true),
                Err(error) => match self.metadata(&path).await {
                    Ok(entry) if entry.is_directory() => Ok(false),
                    _ => Err(error),
                },
            }
        })
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, Result<()>>;

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, Result<()>>;

    fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, Result<()>>;

    fn remove_tree(&self, _path: &str) -> Option<BoxFuture<'_, Result<()>>> {
        None
    }

    fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Reader>>;

    fn open_write(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Writer>>;

    fn open_write_sized(
        &self,
        path: &str,
        offset: u64,
        _size: u64,
        _modified: Option<SystemTime>,
    ) -> BoxFuture<'_, Result<Writer>> {
        self.open_write(path, offset)
    }

    fn can_read_from_offset(&self) -> bool {
        true
    }

    fn can_append(&self) -> bool {
        true
    }

    fn can_set_modified(&self) -> bool {
        false
    }

    fn set_modified(&self, path: &str, _modified: SystemTime) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move { Err(Error::new(ErrorKind::Other, format!("{path}: unsupported"))) })
    }

    fn properties(&self, path: &str) -> BoxFuture<'_, Result<Properties>> {
        let path = path.to_string();
        Box::pin(async move { self.metadata(&path).await.map(Properties::from_entry) })
    }

    fn can_set_permissions(&self) -> bool {
        false
    }

    fn set_permissions(&self, path: &str, _mode: u32) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move { Err(Error::new(ErrorKind::Unsupported, path)) })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn checksum_algorithms(&self) -> BoxFuture<'_, Vec<HashAlgorithm>> {
        Box::pin(async { Vec::new() })
    }

    fn checksum(&self, path: &str, _algorithm: HashAlgorithm) -> BoxFuture<'_, Result<Vec<u8>>> {
        let error = crate::checksum::unsupported(path);
        Box::pin(async move { Err(error) })
    }

    fn join(&self, base: &str, name: &str) -> String;

    fn check_name(&self, name: &str) -> Result<()> {
        if is_safe_name(name) {
            Ok(())
        } else {
            Err(invalid_name(name))
        }
    }

    fn child(&self, base: &str, name: &str) -> Result<String> {
        self.check_name(name)?;
        Ok(self.join(base, name))
    }

    fn parent(&self, path: &str) -> Option<String>;

    fn file_name<'a>(&self, path: &'a str) -> &'a str {
        path.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            .unwrap_or(path)
    }
}

// Operations

pub async fn remove_recursive(file_system: &dyn FileSystem, path: &str) -> Result<()> {
    if let Some(removal) = file_system.remove_tree(path) {
        return removal.await;
    }
    let root = file_system.metadata(path).await?;
    if !root.is_directory() || root.is_link {
        return file_system.remove_file(path).await;
    }
    let mut pending = vec![path.to_string()];
    let mut directories = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in file_system.list(&directory).await? {
            let Ok(child) = file_system.child(&directory, &entry.name) else {
                continue;
            };
            if entry.is_directory() && !entry.is_link {
                pending.push(child);
            } else {
                file_system.remove_file(&child).await?;
            }
        }
        directories.push(directory);
    }
    for directory in directories.iter().rev() {
        file_system.remove_directory(directory).await?;
    }
    Ok(())
}

pub async fn create_directory_all(file_system: &dyn FileSystem, path: &str) -> Result<()> {
    let mut missing = Vec::new();
    let mut current = path.to_string();
    loop {
        match file_system.metadata(&current).await {
            Ok(entry) if entry.is_directory() => break,
            Ok(_) => return Err(Error::new(ErrorKind::NotADirectory, current)),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let parent = file_system
                    .parent(&current)
                    .filter(|parent| !parent.is_empty() && parent.len() < current.len());
                missing.push(current);
                match parent {
                    Some(parent) => current = parent,
                    None => break,
                }
            }
            Err(error) => return Err(error),
        }
    }
    for directory in missing.iter().rev() {
        file_system.ensure_directory(directory).await?;
    }
    Ok(())
}

pub fn can_resume(source: &dyn FileSystem, target: &dyn FileSystem) -> bool {
    source.can_read_from_offset() && target.can_append()
}

/// Whether both paths reach the same file or folder, as far as that can be told, so a copy
/// would replace its own source.
pub async fn is_same_file(
    source: &dyn FileSystem,
    source_path: &str,
    target: &dyn FileSystem,
    target_path: &str,
) -> bool {
    if source.is_remote() != target.is_remote() {
        return false;
    }
    match source.file_key(source_path).await {
        Some(key) => target.file_key(target_path).await == Some(key),
        None => false,
    }
}

/// Whether the path is the folder itself or lies somewhere inside it, also where the path does
/// not exist yet.
pub async fn is_same_or_inside(
    file_system: &dyn FileSystem,
    folder: &str,
    other: &dyn FileSystem,
    path: &str,
) -> bool {
    if file_system.is_remote() != other.is_remote() {
        return false;
    }
    let Some(key) = file_system.file_key(folder).await else {
        return false;
    };
    let mut current = Some(path.to_string());
    while let Some(path) = current {
        if other.file_key(&path).await.as_ref() == Some(&key) {
            return true;
        }
        current = other
            .parent(&path)
            .filter(|parent| parent.len() < path.len());
    }
    false
}

pub async fn copy_file(
    source: &dyn FileSystem,
    from: &str,
    target: &dyn FileSystem,
    to: &str,
    resume: bool,
) -> Result<u64> {
    let offset = if resume && can_resume(source, target) {
        match target.metadata(to).await {
            Ok(entry) => entry.size.unwrap_or(0),
            Err(error) if error.kind() == ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        }
    } else {
        0
    };
    let total = source.metadata(from).await?.size.unwrap_or(0);
    if resume && offset >= total && offset > 0 {
        return Ok(0);
    }
    let mut reader = source.open_read(from, offset).await?;
    let mut writer = target
        .open_write_sized(to, offset, total.saturating_sub(offset), None)
        .await?;
    let copied = tokio::io::copy(&mut reader, &mut writer)
        .await
        .map_err(|error| Error::from_io(&error, to))?;
    writer
        .shutdown()
        .await
        .map_err(|error| Error::from_io(&error, to))?;
    Ok(copied)
}

pub async fn read_head(file_system: &dyn FileSystem, path: &str, limit: usize) -> Result<Vec<u8>> {
    let reader = file_system.open_read(path, 0).await?;
    let mut bytes = Vec::new();
    reader
        .take(u64::try_from(limit).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| Error::from_io(&error, path))?;
    Ok(bytes)
}

// Servers skip empty and `.` parts of a path, so `/srv//a/./b/` and `/srv/a/b` are one file.
fn normal_server_path(path: &str) -> String {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = parts.join("/");
    if path.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

pub(crate) fn differs_only_in_case(from: &str, to: &str) -> bool {
    from != to && from.to_lowercase() == to.to_lowercase()
}

pub fn is_valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

// Names

pub const WINDOWS_RESERVED_NAMES: [&str; 32] = [
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4",
    "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
}

pub fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

pub fn is_safe_windows_name(name: &str) -> bool {
    is_safe_name(name)
        && !name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
        })
        && !name.ends_with(['.', ' '])
        && !is_windows_reserved(name)
}

pub fn is_safe_local_name(name: &str) -> bool {
    if cfg!(windows) {
        is_safe_windows_name(name)
    } else {
        is_safe_name(name)
    }
}

pub fn fallback_name(text: &str) -> Option<String> {
    let replaced: String = text
        .trim()
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let mut name = replaced.trim_end_matches(['.', ' ']).to_string();
    if is_windows_reserved(&name) {
        name.insert(0, '_');
    }
    is_safe_windows_name(&name).then_some(name)
}

pub fn invalid_name(name: &str) -> Error {
    Error::new(ErrorKind::InvalidName, name)
}

pub fn shown_child(file_system: &dyn FileSystem, directory: &str, name: &str) -> String {
    let base = file_system.join(directory, "");
    let separator = if base.ends_with(['/', '\\']) { "" } else { "/" };
    format!("{base}{separator}{}", shown_name(name))
}

// Names from a server or another user reach the terminal: control characters such as ESC could
// rewrite the output, set the window title or fill the clipboard (OSC 52), and bidirectional
// formatting characters could make one name look like another.
pub fn shown_name(name: &str) -> Cow<'_, str> {
    let is_unsafe = |character: char| character.is_control() || is_bidi_control(character);
    if !name.chars().any(is_unsafe) {
        return Cow::Borrowed(name);
    }
    let mut shown = String::with_capacity(name.len() + 8);
    for character in name
        .chars()
        .filter(|&character| !is_bidi_control(character))
    {
        if character.is_control() {
            shown.extend(character.escape_debug());
        } else {
            shown.push(character);
        }
    }
    Cow::Owned(shown)
}

// Editable fields must keep the real name and therefore show it as it is; this spells out the
// characters such a field hides or reorders, for a warning next to it.
pub fn revealed_name(name: &str) -> Option<String> {
    let is_hidden = |character: char| character.is_control() || is_bidi_control(character);
    if !name.chars().any(is_hidden) {
        return None;
    }
    let mut revealed = String::with_capacity(name.len() + 16);
    for character in name.chars() {
        if is_hidden(character) {
            revealed.extend(character.escape_unicode());
        } else {
            revealed.push(character);
        }
    }
    Some(revealed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalFileSystem;

    #[test]
    fn shown_names_mask_control_and_drop_bidi_characters() {
        assert!(matches!(
            shown_name("Grüße 日本.txt"),
            Cow::Borrowed("Grüße 日本.txt")
        ));
        assert_eq!(
            shown_name("a\u{1b}]52;c;cm0gLXJm\u{7}b"),
            r"a\u{1b}]52;c;cm0gLXJm\u{7}b"
        );
        assert_eq!(shown_name("line\r\n\t\u{9b}2K"), r"line\r\n\t\u{9b}2K");
        assert_eq!(shown_name("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
        assert_eq!(shown_name("\u{2066}x\u{200F}"), "x");
        assert_eq!(shown_name(&shown_name("a\u{1b}b")), r"a\u{1b}b");
    }

    #[test]
    fn revealed_names_spell_out_hidden_characters() {
        assert_eq!(revealed_name("Grüße 日本.txt"), None);
        assert_eq!(
            revealed_name("invoice\u{202E}fdp.exe").as_deref(),
            Some(r"invoice\u{202e}fdp.exe")
        );
        assert_eq!(
            revealed_name("a\u{1b}[31m\tb\u{2067}").as_deref(),
            Some(r"a\u{1b}[31m\u{9}b\u{2067}")
        );
    }

    #[tokio::test]
    async fn files_copy_and_resume() {
        let directory = std::env::temp_dir().join(format!("hoplix-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let source = directory.join("source.bin").to_string_lossy().into_owned();
        let target = directory.join("target.bin").to_string_lossy().into_owned();
        std::fs::write(&source, b"0123456789").expect("writing failed");

        let local = LocalFileSystem;
        assert_eq!(
            copy_file(&local, &source, &local, &target, false).await,
            Ok(10)
        );
        std::fs::write(&target, b"0123").expect("truncating failed");
        assert_eq!(
            copy_file(&local, &source, &local, &target, true).await,
            Ok(6)
        );
        assert_eq!(
            std::fs::read(&target).expect("reading failed"),
            b"0123456789"
        );
        assert_eq!(
            copy_file(&local, &source, &local, &target, true).await,
            Ok(0)
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn heads_stop_at_the_limit() {
        let directory = std::env::temp_dir().join(format!("hoplix-head-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let path = directory.join("data.bin").to_string_lossy().into_owned();
        std::fs::write(&path, b"0123456789").expect("writing failed");

        let local = LocalFileSystem;
        assert_eq!(read_head(&local, &path, 4).await, Ok(b"0123".to_vec()));
        assert_eq!(
            read_head(&local, &path, 64).await,
            Ok(b"0123456789".to_vec())
        );
        let missing = directory.join("missing").to_string_lossy().into_owned();
        assert!(read_head(&local, &missing, 4).await.is_err());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn missing_parent_folders_are_created() {
        let directory = std::env::temp_dir().join(format!("hoplix-mkdirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let nested = directory.join("a").join("b").join("c");
        let text = nested.to_string_lossy().into_owned();

        let local = LocalFileSystem;
        assert_eq!(create_directory_all(&local, &text).await, Ok(()));
        assert!(nested.is_dir());
        assert_eq!(create_directory_all(&local, &text).await, Ok(()));

        let file = directory.join("file.txt");
        std::fs::write(&file, b"x").expect("writing failed");
        let below_file = file.join("sub").to_string_lossy().into_owned();
        assert!(create_directory_all(&local, &below_file).await.is_err());
        let error = create_directory_all(&local, &file.to_string_lossy())
            .await
            .expect_err("a file is not a folder");
        assert_eq!(error.kind(), ErrorKind::NotADirectory);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn the_same_file_is_found_however_the_path_is_written() {
        let directory = crate::test_support::temporary_directory("files", "same");
        let folder = directory.join("folder");
        std::fs::create_dir_all(folder.join("sub")).expect("creating failed");
        std::fs::create_dir_all(directory.join("folder2")).expect("creating failed");
        let file = folder.join("a.txt");
        std::fs::write(&file, b"a").expect("writing failed");
        std::fs::write(folder.join("b.txt"), b"a").expect("writing failed");
        let linked = directory.join("linked");
        crate::test_support::link_folder(&folder, &linked);
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
        let local = LocalFileSystem;

        let mut same = vec![
            text(&file),
            text(&linked.join("a.txt")),
            text(&folder.join("sub").join("..").join("a.txt")),
        ];
        if cfg!(windows) {
            same.push(text(&file).to_uppercase().replace('\\', "/"));
        }
        for path in &same {
            assert!(
                is_same_file(&local, &text(&file), &local, path).await,
                "{path}"
            );
        }
        for path in [
            folder.join("b.txt"),
            folder.join("missing.txt"),
            directory.join("a.txt"),
        ] {
            assert!(!is_same_file(&local, &text(&file), &local, &text(&path)).await);
        }

        let inside = [
            text(&folder),
            format!("{}{}", text(&folder), std::path::MAIN_SEPARATOR),
            text(&folder.join("sub")),
            text(&folder.join("new").join("deeper")),
            text(&linked.join("new")),
        ];
        for path in &inside {
            assert!(
                is_same_or_inside(&local, &text(&folder), &local, path).await,
                "{path}"
            );
        }
        for path in [directory.clone(), directory.join("folder2").join("new")] {
            assert!(!is_same_or_inside(&local, &text(&folder), &local, &text(&path)).await);
        }
        LocalFileSystem
            .remove_file(&text(&linked))
            .await
            .expect("removing the link failed");
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn server_paths_lose_empty_and_dot_parts() {
        assert_eq!(normal_server_path("/srv//www/./a.txt"), "/srv/www/a.txt");
        assert_eq!(normal_server_path("/srv/www/"), "/srv/www");
        assert_eq!(normal_server_path("/"), "/");
        assert_eq!(normal_server_path("docs/../a.txt"), "docs/../a.txt");
    }

    #[test]
    fn names_reject_separators_and_dots() {
        assert!(is_valid_name("report.pdf"));
        assert!(is_valid_name(" spaced name "));
        for name in ["", "  ", ".", "..", "a/b", "a\\b", "nul\0"] {
            assert!(!is_valid_name(name), "{name:?}");
        }
    }

    #[test]
    fn listed_names_must_be_one_path_component() {
        for name in [
            "report.pdf",
            " spaced ",
            "...",
            "..\\escape.txt",
            "a:b",
            "C:\\x",
            "what?",
        ] {
            assert!(is_safe_name(name), "{name:?}");
        }
        for name in ["", ".", "..", "a/b", "../x", "/abs", "dir/", "nul\0"] {
            assert!(!is_safe_name(name), "{name:?}");
        }
    }

    #[test]
    fn windows_names_reject_separators_streams_and_devices() {
        for name in [
            "report.pdf",
            " spaced",
            "...a",
            "CONSOLE.txt",
            "com10",
            "LPT.txt",
        ] {
            assert!(is_safe_windows_name(name), "{name:?}");
        }
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "..\\escape.txt",
            "C:\\abs-escape.txt",
            "a:b",
            "file.txt:stream",
            "what?.txt",
            "star*",
            "quote\"",
            "less<",
            "more>",
            "pipe|",
            "tab\tname",
            "line\nbreak",
            "trailing.",
            "trailing ",
            "CON",
            "con.txt",
            "NUL .txt",
            "Com1",
            "lpt9.log",
            "COM¹",
            "CONOUT$",
        ] {
            assert!(!is_safe_windows_name(name), "{name:?}");
        }
        assert_eq!(fallback_name("demo-bucket").as_deref(), Some("demo-bucket"));
        assert_eq!(
            fallback_name("files.example.test:2222").as_deref(),
            Some("files.example.test_2222")
        );
        assert_eq!(fallback_name("::1:2222").as_deref(), Some("__1_2222"));
        assert_eq!(fallback_name("con").as_deref(), Some("_con"));
        assert_eq!(fallback_name("host.").as_deref(), Some("host"));
        for text in ["", " ", ".", ".."] {
            assert_eq!(fallback_name(text), None, "{text:?}");
        }
        assert_eq!(fallback_name("/").as_deref(), Some("_"));
        assert_eq!(is_safe_local_name("a:b"), !cfg!(windows));
        assert_eq!(invalid_name("..").kind(), ErrorKind::InvalidName);
    }
}
