use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::sync::{copy_request, delete_entry};
use crate::{
    CompareOptions, Error, Pattern, SyncEndpoint, TransferRequest, create_directory_all,
    is_safe_name,
};

// Constants

pub const DEFAULT_WATCH_INTERVAL: Duration = Duration::from_secs(2);
pub const MIN_WATCH_INTERVAL: u64 = 1;
pub const MAX_WATCH_INTERVAL: u64 = 60;
pub const DEFAULT_WATCH_EXCLUDE: &str = "*.tmp; ~$*; .git/";
pub const DEFAULT_SETTLE: Duration = Duration::from_secs(1);
const MAX_DEPTH: usize = 64;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub is_directory: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub entries: BTreeMap<String, Stamp>,
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchOptions {
    pub recursive: bool,
    pub delete: bool,
    pub exclude: Vec<Pattern>,
    pub settle: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchChange {
    CreateDirectory(String),
    Upload {
        path: String,
        size: u64,
        modified: Option<SystemTime>,
    },
    Delete {
        path: String,
        is_directory: bool,
    },
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    observed: Option<Stamp>,
    since: Instant,
    polls: u32,
}

#[derive(Debug, Clone)]
pub struct Watcher {
    options: WatchOptions,
    baseline: BTreeMap<String, Stamp>,
    pending: HashMap<String, Pending>,
}

// Options

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            delete: false,
            exclude: Pattern::parse_list(DEFAULT_WATCH_EXCLUDE),
            settle: DEFAULT_SETTLE,
        }
    }
}

impl WatchOptions {
    pub fn includes(&self, name: &str, path: &str) -> bool {
        !self
            .exclude
            .iter()
            .any(|pattern| pattern.excludes(name, path))
    }

    pub fn compare_options(&self) -> CompareOptions {
        CompareOptions {
            recursive: self.recursive,
            exclude: self.exclude.clone(),
            ..CompareOptions::default()
        }
    }
}

pub fn watch_interval(text: &str) -> Option<Duration> {
    text.trim()
        .parse::<u64>()
        .ok()
        .filter(|seconds| (MIN_WATCH_INTERVAL..=MAX_WATCH_INTERVAL).contains(seconds))
        .map(Duration::from_secs)
}

// Changes

impl WatchChange {
    pub fn path(&self) -> &str {
        match self {
            Self::CreateDirectory(path) | Self::Upload { path, .. } | Self::Delete { path, .. } => {
                path
            }
        }
    }

    pub fn is_upload(&self) -> bool {
        matches!(self, Self::Upload { .. })
    }

    fn order(&self) -> (u8, usize) {
        match self {
            Self::Delete {
                is_directory: false,
                ..
            } => (0, 0),
            Self::Delete {
                path,
                is_directory: true,
            } => (1, usize::MAX - path.matches('/').count()),
            Self::CreateDirectory(_) => (2, 0),
            Self::Upload { .. } => (3, 0),
        }
    }
}

// Scanning

pub fn scan(root: &Path, options: &WatchOptions) -> io::Result<Snapshot> {
    if !fs::metadata(root)?.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    let mut snapshot = Snapshot::default();
    let mut folders = vec![(String::new(), root.to_path_buf(), 0usize)];
    while let Some((prefix, folder, depth)) = folders.pop() {
        let items = match fs::read_dir(&folder) {
            Ok(items) => items,
            Err(error) if prefix.is_empty() => return Err(error),
            Err(_) => {
                snapshot.unreadable.push(prefix);
                continue;
            }
        };
        for item in items {
            let Ok(item) = item else {
                snapshot.unreadable.push(prefix.clone());
                continue;
            };
            let Some(name) = item.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let path = join(&prefix, &name);
            if !is_safe_name(&name) || !options.includes(&name, &path) {
                continue;
            }
            let full = item.path();
            let metadata = match fs::symlink_metadata(&full) {
                Ok(metadata) if metadata.file_type().is_symlink() => match fs::metadata(&full) {
                    Ok(target) if target.is_file() => target,
                    _ => continue,
                },
                Ok(metadata) => metadata,
                Err(_) => {
                    snapshot.unreadable.push(path);
                    continue;
                }
            };
            if metadata.is_dir() {
                if !options.recursive {
                    continue;
                }
                if depth + 1 < MAX_DEPTH {
                    folders.push((path.clone(), full, depth + 1));
                } else {
                    snapshot.unreadable.push(path.clone());
                }
                snapshot.entries.insert(
                    path,
                    Stamp {
                        is_directory: true,
                        size: 0,
                        modified: None,
                    },
                );
            } else {
                snapshot.entries.insert(
                    path,
                    Stamp {
                        is_directory: false,
                        size: metadata.len(),
                        modified: metadata.modified().ok(),
                    },
                );
            }
        }
    }
    Ok(snapshot)
}

pub fn local_path(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |base, part| base.join(part))
}

pub fn can_read(root: &Path, path: &str) -> bool {
    fs::File::open(local_path(root, path)).is_ok()
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn is_within(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

// Watching

impl Watcher {
    pub fn new(options: WatchOptions, initial: &Snapshot) -> Self {
        Self {
            options,
            baseline: initial.entries.clone(),
            pending: HashMap::new(),
        }
    }

    pub fn options(&self) -> &WatchOptions {
        &self.options
    }

    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    pub fn poll(
        &mut self,
        snapshot: &Snapshot,
        now: Instant,
        ready: impl Fn(&str) -> bool,
    ) -> Vec<WatchChange> {
        let mut differing: BTreeSet<String> = snapshot
            .entries
            .iter()
            .filter(|(path, stamp)| self.baseline.get(*path) != Some(stamp))
            .map(|(path, _)| path.clone())
            .collect();
        differing.extend(
            self.baseline
                .keys()
                .filter(|path| !snapshot.entries.contains_key(*path))
                .filter(|path| {
                    !snapshot
                        .unreadable
                        .iter()
                        .any(|folder| is_within(path, folder))
                })
                .cloned(),
        );
        self.pending.retain(|path, _| differing.contains(path));
        for path in &differing {
            let observed = snapshot.entries.get(path).copied();
            match self.pending.get_mut(path) {
                Some(pending) if pending.observed == observed => pending.polls += 1,
                _ => {
                    self.pending.insert(
                        path.clone(),
                        Pending {
                            observed,
                            since: now,
                            polls: 1,
                        },
                    );
                }
            }
        }
        let mut changes = Vec::new();
        for path in differing {
            let Some(pending) = self.pending.get(&path).copied() else {
                continue;
            };
            let settled = pending.polls >= 2
                && now.saturating_duration_since(pending.since) >= self.options.settle;
            if !settled {
                continue;
            }
            let previous = self.baseline.get(&path).copied();
            match pending.observed {
                Some(stamp) => {
                    let parent_ready = parent(&path).is_none_or(|parent| {
                        self.baseline
                            .get(parent)
                            .is_some_and(|stamp| stamp.is_directory)
                    });
                    if !parent_ready || (!stamp.is_directory && !ready(&path)) {
                        continue;
                    }
                    if let Some(old) = previous
                        && old.is_directory != stamp.is_directory
                        && self.options.delete
                    {
                        changes.push(WatchChange::Delete {
                            path: path.clone(),
                            is_directory: old.is_directory,
                        });
                    }
                    changes.push(if stamp.is_directory {
                        WatchChange::CreateDirectory(path.clone())
                    } else {
                        WatchChange::Upload {
                            path: path.clone(),
                            size: stamp.size,
                            modified: stamp.modified,
                        }
                    });
                    self.baseline.insert(path.clone(), stamp);
                }
                None => {
                    if let Some(old) = previous
                        && self.options.delete
                    {
                        changes.push(WatchChange::Delete {
                            path: path.clone(),
                            is_directory: old.is_directory,
                        });
                    }
                    self.baseline.remove(&path);
                }
            }
            self.pending.remove(&path);
        }
        changes.sort_by_key(WatchChange::order);
        changes
    }
}

// Applying

pub async fn prepare_target(remote: &SyncEndpoint) -> crate::Result<()> {
    create_directory_all(remote.file_system.as_ref(), &remote.path).await
}

pub async fn apply_structure(
    changes: &[WatchChange],
    remote: &SyncEndpoint,
) -> Vec<(String, Error)> {
    let mut failures = Vec::new();
    let mut folders = HashMap::new();
    for change in changes {
        let result = match change {
            WatchChange::CreateDirectory(path) => ensure_folder(remote, path, &mut folders).await,
            WatchChange::Delete { path, is_directory } => {
                delete_entry(remote, path, *is_directory).await
            }
            WatchChange::Upload { path, .. } => match parent(path) {
                Some(parent) => ensure_folder(remote, parent, &mut folders).await,
                None => continue,
            },
        };
        if let Err(error) = result {
            failures.push((change.path().to_string(), error));
        }
    }
    failures
}

async fn ensure_folder(
    remote: &SyncEndpoint,
    path: &str,
    folders: &mut HashMap<String, crate::Result<()>>,
) -> crate::Result<()> {
    if let Some(result) = folders.get(path) {
        return result.clone();
    }
    let result = match remote.resolve(path) {
        Ok(full) => create_directory_all(remote.file_system.as_ref(), &full).await,
        Err(error) => Err(error),
    };
    if result.is_ok() {
        let mut ancestor = Some(path);
        while let Some(folder) = ancestor {
            folders.insert(folder.to_string(), Ok(()));
            ancestor = parent(folder);
        }
    } else {
        folders.insert(path.to_string(), result.clone());
    }
    result
}

pub fn upload_request(
    local: &SyncEndpoint,
    remote: &SyncEndpoint,
    path: &str,
) -> crate::Result<TransferRequest> {
    copy_request(local, remote, path)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{ErrorKind, LocalFileSystem};

    // Helpers

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_773_579_600 + seconds)
    }

    fn file(size: u64, seconds: u64) -> Stamp {
        Stamp {
            is_directory: false,
            size,
            modified: Some(at(seconds)),
        }
    }

    fn folder() -> Stamp {
        Stamp {
            is_directory: true,
            size: 0,
            modified: None,
        }
    }

    fn snapshot(entries: &[(&str, Stamp)]) -> Snapshot {
        Snapshot {
            entries: entries
                .iter()
                .map(|(path, stamp)| ((*path).to_string(), *stamp))
                .collect(),
            unreadable: Vec::new(),
        }
    }

    struct Clock(Instant);

    impl Clock {
        fn after(&self, seconds: u64) -> Instant {
            self.0 + Duration::from_secs(seconds)
        }
    }

    fn options(delete: bool) -> WatchOptions {
        WatchOptions {
            delete,
            ..WatchOptions::default()
        }
    }

    fn upload(path: &str, stamp: Stamp) -> WatchChange {
        WatchChange::Upload {
            path: path.to_string(),
            size: stamp.size,
            modified: stamp.modified,
        }
    }

    fn always(_: &str) -> bool {
        true
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("hoplix-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("creating the test directory failed");
        directory
    }

    // Debouncing

    #[test]
    fn new_files_are_uploaded_once_after_they_stay_unchanged() {
        let clock = Clock(Instant::now());
        let mut watcher = Watcher::new(options(false), &Snapshot::default());
        let current = snapshot(&[("demo.txt", file(5, 0))]);
        assert!(watcher.poll(&current, clock.after(0), always).is_empty());
        assert_eq!(watcher.waiting(), 1);
        assert_eq!(
            watcher.poll(&current, clock.after(2), always),
            [upload("demo.txt", file(5, 0))]
        );
        assert!(watcher.poll(&current, clock.after(4), always).is_empty());
        assert_eq!(watcher.waiting(), 0);
    }

    #[test]
    fn files_still_being_written_wait_until_they_are_complete() {
        let clock = Clock(Instant::now());
        let mut watcher = Watcher::new(options(false), &Snapshot::default());
        for step in 0..5 {
            let growing = snapshot(&[("big.bin", file(step * 1000, step))]);
            assert!(
                watcher
                    .poll(&growing, clock.after(step * 2), always)
                    .is_empty()
            );
        }
        let complete = snapshot(&[("big.bin", file(5000, 5))]);
        assert!(watcher.poll(&complete, clock.after(10), always).is_empty());
        assert_eq!(
            watcher.poll(&complete, clock.after(12), always),
            [upload("big.bin", file(5000, 5))]
        );
        assert!(watcher.poll(&complete, clock.after(14), always).is_empty());
    }

    #[test]
    fn quick_polls_wait_for_the_settle_time() {
        let clock = Clock(Instant::now());
        let mut watcher = Watcher::new(options(false), &Snapshot::default());
        let current = snapshot(&[("demo.txt", file(5, 0))]);
        let start = clock.after(0);
        assert!(watcher.poll(&current, start, always).is_empty());
        let soon = start + Duration::from_millis(400);
        assert!(watcher.poll(&current, soon, always).is_empty());
        assert_eq!(watcher.poll(&current, clock.after(1), always).len(), 1);
    }

    #[test]
    fn changed_times_or_sizes_upload_again_and_reverted_changes_do_not() {
        let clock = Clock(Instant::now());
        let initial = snapshot(&[("a.txt", file(5, 0)), ("b.txt", file(5, 0))]);
        let mut watcher = Watcher::new(options(false), &initial);
        let edited = snapshot(&[("a.txt", file(5, 30)), ("b.txt", file(7, 0))]);
        assert!(watcher.poll(&edited, clock.after(0), always).is_empty());
        assert!(watcher.poll(&initial, clock.after(2), always).is_empty());
        assert_eq!(watcher.waiting(), 0);
        assert!(watcher.poll(&edited, clock.after(4), always).is_empty());
        assert_eq!(
            watcher.poll(&edited, clock.after(6), always),
            [upload("a.txt", file(5, 30)), upload("b.txt", file(7, 0))]
        );
    }

    #[test]
    fn busy_or_unreadable_files_stay_waiting() {
        let clock = Clock(Instant::now());
        let mut watcher = Watcher::new(options(false), &Snapshot::default());
        let current = snapshot(&[("locked.txt", file(5, 0))]);
        watcher.poll(&current, clock.after(0), always);
        assert!(watcher.poll(&current, clock.after(2), |_| false).is_empty());
        assert!(watcher.poll(&current, clock.after(4), |_| false).is_empty());
        assert_eq!(watcher.waiting(), 1);
        assert_eq!(watcher.poll(&current, clock.after(6), always).len(), 1);
    }

    // Folders and deletions

    #[test]
    fn new_folders_are_created_before_their_files_are_uploaded() {
        let clock = Clock(Instant::now());
        let mut watcher = Watcher::new(options(false), &Snapshot::default());
        let current = snapshot(&[
            ("docs", folder()),
            ("docs/inner", folder()),
            ("docs/inner/note.txt", file(3, 0)),
            ("top.txt", file(1, 0)),
        ]);
        watcher.poll(&current, clock.after(0), always);
        assert_eq!(
            watcher.poll(&current, clock.after(2), always),
            [
                WatchChange::CreateDirectory("docs".to_string()),
                WatchChange::CreateDirectory("docs/inner".to_string()),
                upload("docs/inner/note.txt", file(3, 0)),
                upload("top.txt", file(1, 0)),
            ]
        );
    }

    #[test]
    fn deletions_follow_the_option_and_remove_files_before_folders() {
        let clock = Clock(Instant::now());
        let initial = snapshot(&[
            ("docs", folder()),
            ("docs/inner", folder()),
            ("docs/inner/note.txt", file(3, 0)),
            ("docs/a.txt", file(3, 0)),
            ("keep.txt", file(1, 0)),
        ]);
        let after = snapshot(&[("keep.txt", file(1, 0))]);
        let mut quiet = Watcher::new(options(false), &initial);
        quiet.poll(&after, clock.after(0), always);
        assert!(quiet.poll(&after, clock.after(2), always).is_empty());
        assert_eq!(quiet.waiting(), 0);
        let mut deleting = Watcher::new(options(true), &initial);
        assert!(deleting.poll(&after, clock.after(0), always).is_empty());
        let delete = |path: &str, is_directory: bool| WatchChange::Delete {
            path: path.to_string(),
            is_directory,
        };
        assert_eq!(
            deleting.poll(&after, clock.after(2), always),
            [
                delete("docs/a.txt", false),
                delete("docs/inner/note.txt", false),
                delete("docs/inner", true),
                delete("docs", true),
            ]
        );
        assert!(deleting.poll(&after, clock.after(4), always).is_empty());
    }

    #[test]
    fn files_that_return_quickly_are_not_deleted() {
        let clock = Clock(Instant::now());
        let initial = snapshot(&[("report.docx", file(9, 0))]);
        let mut watcher = Watcher::new(options(true), &initial);
        assert!(
            watcher
                .poll(&Snapshot::default(), clock.after(0), always)
                .is_empty()
        );
        let saved = snapshot(&[("report.docx", file(10, 5))]);
        assert!(watcher.poll(&saved, clock.after(2), always).is_empty());
        assert_eq!(
            watcher.poll(&saved, clock.after(4), always),
            [upload("report.docx", file(10, 5))]
        );
    }

    #[test]
    fn unreadable_folders_keep_what_was_known_inside() {
        let clock = Clock(Instant::now());
        let initial = snapshot(&[("private", folder()), ("private/a.txt", file(1, 0))]);
        let mut watcher = Watcher::new(options(true), &initial);
        let mut current = snapshot(&[("private", folder())]);
        current.unreadable.push("private".to_string());
        watcher.poll(&current, clock.after(0), always);
        assert!(watcher.poll(&current, clock.after(2), always).is_empty());
        assert_eq!(watcher.waiting(), 0);
    }

    #[test]
    fn a_file_replaced_by_a_folder_is_deleted_first_when_allowed() {
        let clock = Clock(Instant::now());
        let initial = snapshot(&[("item", file(1, 0))]);
        let current = snapshot(&[("item", folder())]);
        let mut watcher = Watcher::new(options(true), &initial);
        watcher.poll(&current, clock.after(0), always);
        assert_eq!(
            watcher.poll(&current, clock.after(2), always),
            [
                WatchChange::Delete {
                    path: "item".to_string(),
                    is_directory: false
                },
                WatchChange::CreateDirectory("item".to_string()),
            ]
        );
    }

    // Scanning

    #[test]
    fn scans_skip_ignored_names_and_optionally_subfolders() {
        let directory = temporary_directory("scan");
        for name in [
            "a.txt",
            "draft.TMP",
            "~$report.docx",
            ".git/config",
            "docs/b.txt",
            "docs/.git/HEAD",
            "docs/inner/c.txt",
        ] {
            let path = local_path(&directory, name);
            fs::create_dir_all(path.parent().expect("a parent")).expect("creating failed");
            fs::write(&path, name).expect("writing failed");
        }
        let recursive = scan(&directory, &WatchOptions::default()).expect("scanning failed");
        assert_eq!(
            recursive
                .entries
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "a.txt",
                "docs",
                "docs/b.txt",
                "docs/inner",
                "docs/inner/c.txt"
            ]
        );
        assert_eq!(recursive.entries["a.txt"].size, 5);
        let flat = WatchOptions {
            recursive: false,
            exclude: Pattern::parse_list("a.*"),
            ..WatchOptions::default()
        };
        let top = scan(&directory, &flat).expect("scanning failed");
        assert_eq!(
            top.entries.keys().map(String::as_str).collect::<Vec<_>>(),
            ["draft.TMP", "~$report.docx"]
        );
        assert!(can_read(&directory, "docs/b.txt"));
        assert!(!can_read(&directory, "docs/missing.txt"));
        let missing = scan(&directory.join("missing"), &WatchOptions::default());
        assert_eq!(
            missing.map_err(|error| error.kind()),
            Err(io::ErrorKind::NotFound)
        );
        fs::remove_dir_all(&directory).expect("cleaning up failed");
    }

    #[test]
    fn intervals_must_be_whole_seconds_from_one_to_sixty() {
        assert_eq!(watch_interval(" 2 "), Some(Duration::from_secs(2)));
        assert_eq!(watch_interval("60"), Some(Duration::from_secs(60)));
        assert_eq!(watch_interval("0"), None);
        assert_eq!(watch_interval("61"), None);
        assert_eq!(watch_interval("1.5"), None);
    }

    // Applying

    #[tokio::test]
    async fn structure_changes_stay_inside_the_server_folder() {
        let directory = temporary_directory("apply");
        let local_root = directory.join("local");
        let remote_root = directory.join("remote");
        fs::create_dir_all(local_root.join("docs")).expect("creating failed");
        fs::create_dir_all(remote_root.join("old")).expect("creating failed");
        fs::write(remote_root.join("gone.txt"), "x").expect("writing failed");
        fs::write(local_root.join("docs").join("a.txt"), "abc").expect("writing failed");
        let local = SyncEndpoint::new(Arc::new(LocalFileSystem), local_root.to_string_lossy());
        let remote = SyncEndpoint::new(Arc::new(LocalFileSystem), remote_root.to_string_lossy());
        let failures = apply_structure(
            &[
                WatchChange::Delete {
                    path: "gone.txt".to_string(),
                    is_directory: false,
                },
                WatchChange::Delete {
                    path: "missing.txt".to_string(),
                    is_directory: false,
                },
                WatchChange::Delete {
                    path: "old".to_string(),
                    is_directory: true,
                },
                WatchChange::CreateDirectory("docs".to_string()),
                WatchChange::CreateDirectory("../outside".to_string()),
            ],
            &remote,
        )
        .await;
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].0, "../outside");
        assert_eq!(failures[0].1.kind(), ErrorKind::InvalidName);
        assert!(!remote_root.join("gone.txt").exists());
        assert!(!remote_root.join("old").exists());
        assert!(remote_root.join("docs").is_dir());
        assert!(!directory.join("outside").exists());
        let request = upload_request(&local, &remote, "docs/a.txt").expect("a request");
        assert_eq!(request.target_name.as_deref(), Some("a.txt"));
        assert_eq!(
            PathBuf::from(&request.target_directory),
            remote_root.join("docs")
        );
        assert!(upload_request(&local, &remote, "../a.txt").is_err());
        assert!(upload_request(&local, &remote, "docs/../../a.txt").is_err());
        fs::remove_dir_all(&directory).expect("cleaning up failed");
    }
    #[tokio::test]
    async fn uploads_into_folders_that_existed_at_the_start_create_them_on_the_server() {
        let directory = temporary_directory("parents");
        let local_root = directory.join("local");
        let remote_root = directory.join("remote");
        fs::create_dir_all(local_root.join("sub")).expect("creating failed");
        fs::create_dir_all(&remote_root).expect("creating failed");
        let local = SyncEndpoint::new(Arc::new(LocalFileSystem), local_root.to_string_lossy());
        let remote = SyncEndpoint::new(Arc::new(LocalFileSystem), remote_root.to_string_lossy());
        let initial = scan(&local_root, &WatchOptions::default()).expect("scanning failed");
        let mut watcher = Watcher::new(options(false), &initial);
        fs::write(remote_root.join("sub"), "x").expect("writing failed");
        fs::create_dir_all(local_root.join("sub").join("new")).expect("creating failed");
        fs::write(local_root.join("sub").join("deep.txt"), "abc").expect("writing failed");
        fs::write(local_root.join("sub").join("other.txt"), "de").expect("writing failed");
        let clock = Clock(Instant::now());
        let current = scan(&local_root, &WatchOptions::default()).expect("scanning failed");
        watcher.poll(&current, clock.after(0), always);
        let changes = watcher.poll(&current, clock.after(2), always);
        assert_eq!(changes.len(), 3);
        let failures = apply_structure(&changes, &remote).await;
        assert_eq!(
            failures
                .iter()
                .map(|(path, error)| (path.as_str(), error.kind()))
                .collect::<Vec<_>>(),
            [
                ("sub/new", ErrorKind::NotADirectory),
                ("sub/deep.txt", ErrorKind::NotADirectory),
                ("sub/other.txt", ErrorKind::NotADirectory),
            ]
        );
        fs::remove_file(remote_root.join("sub")).expect("deleting failed");
        fs::write(local_root.join("sub").join("deep.txt"), "abcd").expect("writing failed");
        let edited = scan(&local_root, &WatchOptions::default()).expect("scanning failed");
        watcher.poll(&edited, clock.after(4), always);
        let retried = watcher.poll(&edited, clock.after(6), always);
        assert_eq!(
            retried.iter().map(WatchChange::path).collect::<Vec<_>>(),
            ["sub/deep.txt"]
        );
        assert!(apply_structure(&retried, &remote).await.is_empty());
        assert!(remote_root.join("sub").is_dir());
        let request = upload_request(&local, &remote, "sub/deep.txt").expect("a request");
        assert!(Path::new(&request.target_directory).is_dir());
        let nested = [
            WatchChange::CreateDirectory("one/two".to_string()),
            upload("three/four/five.txt", file(1, 0)),
            upload("../six/seven.txt", file(1, 0)),
        ];
        let failures = apply_structure(&nested, &remote).await;
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].0, "../six/seven.txt");
        assert!(remote_root.join("one").join("two").is_dir());
        assert!(remote_root.join("three").join("four").is_dir());
        assert!(!directory.join("six").exists());
        fs::remove_dir_all(&directory).expect("cleaning up failed");
    }

    #[tokio::test]
    async fn a_missing_server_folder_is_created_when_watching_starts() {
        let directory = temporary_directory("target");
        let missing = directory.join("remote").join("inner");
        let remote = SyncEndpoint::new(Arc::new(LocalFileSystem), missing.to_string_lossy());
        assert_eq!(prepare_target(&remote).await, Ok(()));
        assert!(missing.is_dir());
        assert_eq!(prepare_target(&remote).await, Ok(()));
        let blocked = directory.join("file.txt");
        fs::write(&blocked, "x").expect("writing failed");
        let remote = SyncEndpoint::new(Arc::new(LocalFileSystem), blocked.to_string_lossy());
        assert_eq!(
            prepare_target(&remote).await.map_err(|error| error.kind()),
            Err(ErrorKind::NotADirectory)
        );
        fs::remove_dir_all(&directory).expect("cleaning up failed");
    }
}
