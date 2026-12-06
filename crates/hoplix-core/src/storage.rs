use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::new_id;

// Reading

/// Reads a saved list; a missing file is `None`, text that is not UTF-8 is `InvalidData`, so that
/// the caller keeps the file instead of saving a damaged copy over it.
pub fn read_if_present(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

// Writing

pub fn write_atomically(path: &Path, content: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let temporary = temporary_path(directory, path);
    let written = write_new(&temporary, content).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written?;
    sync_directory(directory);
    Ok(())
}

pub fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

// Helpers

fn temporary_path(directory: &Path, path: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", new_id()));
    directory.join(name)
}

fn write_new(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

#[cfg(unix)]
fn sync_directory(directory: &Path) {
    // The rename already succeeded; some file systems refuse to sync a directory.
    let _ = fs::File::open(directory).and_then(|directory| directory.sync_all());
}

#[cfg(not(unix))]
fn sync_directory(_directory: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temporary_directory;

    #[test]
    fn files_are_replaced_without_leftovers() {
        let directory = temporary_directory("storage", "replace");
        let path = directory.join("sub").join("sites.conf");
        write_atomically(&path, b"first").expect("writing failed");
        write_atomically(&path, b"second").expect("replacing failed");
        assert_eq!(fs::read(&path).expect("readable"), b"second");
        let names: Vec<_> = fs::read_dir(directory.join("sub"))
            .expect("listable")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(names, ["sites.conf"]);
        remove_if_present(&path).expect("removing failed");
        remove_if_present(&path).expect("removing a missing file failed");
        assert!(!path.exists());
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn saved_lists_are_read_as_text_if_present() {
        let directory = temporary_directory("storage", "read");
        let path = directory.join("history.conf");
        assert_eq!(read_if_present(&path).expect("reading failed"), None);
        fs::write(&path, "[entry]").expect("writing failed");
        assert_eq!(
            read_if_present(&path).expect("reading failed").as_deref(),
            Some("[entry]")
        );
        fs::write(&path, [b'[', 0xff, b']']).expect("writing failed");
        assert_eq!(
            read_if_present(&path).expect_err("read").kind(),
            io::ErrorKind::InvalidData
        );
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn failed_writes_keep_the_old_file() {
        let directory = temporary_directory("storage", "failed");
        let path = directory.join("sites.conf");
        fs::create_dir_all(&path).expect("blocking failed");
        fs::write(path.join("inside"), b"x").expect("writing failed");
        assert!(write_atomically(&path, b"new").is_err());
        assert!(path.join("inside").exists());
        assert_eq!(fs::read_dir(&directory).expect("listable").count(), 1);
        assert!(remove_if_present(&path).is_err());
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let directory = temporary_directory("storage", "private");
        let path = directory.join("secrets.vault");
        write_atomically(&path, b"secret").expect("writing failed");
        let mode = fs::metadata(&path).expect("readable").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
