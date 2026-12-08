use std::collections::HashMap;
use std::path::Path;

use tokio::sync::mpsc;
use tokio::time::timeout;

use super::*;
use crate::test_support::{CaseFileSystem, link_folder, temporary_directory};
use crate::{
    BoxFuture, Conflict, ConflictDecision, EntryKind, Error, ExistingName, JobStatus,
    LocalFileSystem, Reader, TransferEvent, Writer, encode_url_path,
};

// Fakes

#[derive(Debug, Default)]
struct MemoryFileSystem {
    folders: HashMap<String, Vec<Entry>>,
    locked: Vec<String>,
    upload_times: bool,
    server: Option<String>,
}

impl MemoryFileSystem {
    fn with_upload_times(mut self) -> Self {
        self.upload_times = true;
        self
    }

    fn with(mut self, folder: &str, entries: Vec<Entry>) -> Self {
        self.folders.insert(folder.to_string(), entries);
        self
    }

    fn locked(mut self, folder: &str) -> Self {
        self.locked.push(folder.to_string());
        self
    }

    fn on(mut self, server: &str) -> Self {
        self.server = Some(server.to_string());
        self
    }
}

fn unsupported<T: Send + 'static>(path: &str) -> BoxFuture<'static, Result<T>> {
    let path = path.to_string();
    Box::pin(async move { Err(Error::new(ErrorKind::Other, path)) })
}

impl FileSystem for MemoryFileSystem {
    fn label(&self) -> Option<String> {
        self.server.clone()
    }

    fn url(&self, path: &str) -> Option<String> {
        let server = self.server.as_ref()?;
        Some(format!("sftp://{server}{}", encode_url_path(path)))
    }

    fn home(&self) -> BoxFuture<'_, Result<String>> {
        Box::pin(async { Ok("/".to_string()) })
    }

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
        if self.locked.iter().any(|locked| locked == path) {
            let path = path.to_string();
            return Box::pin(async move { Err(Error::new(ErrorKind::PermissionDenied, path)) });
        }
        let found = self
            .folders
            .get(path)
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::NotFound, path));
        Box::pin(async move { found })
    }

    fn can_set_modified(&self) -> bool {
        !self.upload_times
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
        unsupported(path)
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        unsupported(path)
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

    fn open_read(&self, path: &str, _offset: u64) -> BoxFuture<'_, Result<Reader>> {
        unsupported(path)
    }

    fn open_write(&self, path: &str, _offset: u64) -> BoxFuture<'_, Result<Writer>> {
        unsupported(path)
    }

    fn join(&self, base: &str, name: &str) -> String {
        format!("{}/{name}", base.trim_end_matches('/'))
    }

    fn parent(&self, path: &str) -> Option<String> {
        path.rsplit_once('/').map(|(parent, _)| parent.to_string())
    }
}

// Helpers

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_001 + seconds)
}

fn file(name: &str, size: u64, seconds: u64) -> Entry {
    Entry {
        name: name.to_string(),
        kind: EntryKind::File,
        size: Some(size),
        modified: Some(at(seconds)),
        is_link: false,
        permissions: None,
        owner: None,
    }
}

fn folder(name: &str) -> Entry {
    Entry {
        name: name.to_string(),
        kind: EntryKind::Directory,
        size: None,
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

fn statuses(entries: &[ComparedEntry]) -> Vec<(&str, CompareStatus)> {
    entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.status))
        .collect()
}

fn compared(path: &str, status: CompareStatus, is_directory: bool) -> ComparedEntry {
    let entry = if is_directory {
        folder(path.rsplit('/').next().unwrap_or(path))
    } else {
        file(path.rsplit('/').next().unwrap_or(path), 10, 0)
    };
    let (left, right) = match status {
        CompareStatus::OnlyLeft => (Some(entry), None),
        CompareStatus::OnlyRight => (None, Some(entry)),
        _ => (Some(entry.clone()), Some(entry)),
    };
    ComparedEntry {
        path: path.to_string(),
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        left,
        right,
        status,
    }
}

fn options(direction: SyncDirection, mode: SyncMode, delete_extra: bool) -> SyncOptions {
    SyncOptions {
        compare: CompareOptions {
            recursive: true,
            ..CompareOptions::default()
        },
        direction,
        mode,
        delete_extra,
    }
}

fn write(path: &Path, content: &[u8], seconds: u64) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("creating failed");
    }
    std::fs::write(path, content).expect("writing failed");
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(at(seconds)))
        .expect("setting the time failed");
}

fn local(path: &Path) -> SyncEndpoint {
    SyncEndpoint::new(Arc::new(LocalFileSystem), path.to_string_lossy())
}

async fn wait_for_jobs(events: &mut mpsc::UnboundedReceiver<TransferEvent>, jobs: &[JobId]) {
    let mut finished = Vec::new();
    timeout(Duration::from_secs(20), async {
        while finished.len() < jobs.len() {
            if let Some(TransferEvent::Updated(snapshot)) = events.recv().await
                && jobs.contains(&snapshot.id)
                && snapshot.status.is_finished()
                && !finished.contains(&snapshot.id)
            {
                assert_eq!(snapshot.status, JobStatus::Completed, "{snapshot:?}");
                finished.push(snapshot.id);
            }
        }
    })
    .await
    .expect("timed out");
}

// Patterns

#[test]
fn patterns_match_like_simple_globs() {
    let pattern = Pattern::new("*.TMP");
    assert!(pattern.matches("cache.tmp"));
    assert!(pattern.matches(".tmp"));
    assert!(!pattern.matches("cache.tmp.txt"));
    assert!(Pattern::new("report-??.pdf").matches("report-07.pdf"));
    assert!(!Pattern::new("report-??.pdf").matches("report-7.pdf"));
    assert!(Pattern::new("a*b*c").matches("aXXbYYc"));
    assert!(!Pattern::new("a*b*c").matches("aXXbYY"));
    assert!(Pattern::new("*").matches(""));
    assert_eq!(
        Pattern::parse_list(" *.tmp; node_modules ,,.git\n")
            .iter()
            .map(Pattern::as_str)
            .collect::<Vec<_>>(),
        ["*.tmp", "node_modules", ".git"]
    );
}

#[test]
fn patterns_ending_in_a_slash_exclude_folders_by_name_or_path() {
    let options = CompareOptions {
        exclude: Pattern::parse_list(".git/; build/output/; *.tmp; docs/*.md"),
        ..CompareOptions::default()
    };
    assert!(!options.includes(".git", ".git"));
    assert!(!options.includes(".GIT", "src/.GIT"));
    assert!(!options.includes("output", "build/output"));
    assert!(options.includes("output", "other/output"));
    assert!(!options.includes("cache.tmp", "a/cache.tmp"));
    assert!(!options.includes("readme.md", "docs/readme.md"));
    assert!(options.includes("readme.md", "readme.md"));
    assert!(options.includes(".github", ".github"));
}

// Comparing

#[test]
fn times_within_the_tolerance_count_as_equal() {
    let left = [file("same.txt", 5, 100), file("newer.txt", 5, 110)];
    let right = [file("same.txt", 5, 101), file("newer.txt", 5, 100)];
    let result = compare_entries("", &left, &right, &CompareOptions::default());
    assert_eq!(
        statuses(&result),
        [
            ("newer.txt", CompareStatus::NewerLeft),
            ("same.txt", CompareStatus::Equal)
        ]
    );
    let strict = CompareOptions {
        time_tolerance: Duration::ZERO,
        ..CompareOptions::default()
    };
    let result = compare_entries("", &right, &left, &strict);
    assert_eq!(
        statuses(&result),
        [
            ("newer.txt", CompareStatus::NewerRight),
            ("same.txt", CompareStatus::NewerLeft)
        ]
    );
}

#[test]
fn coarse_listing_times_are_compared_at_their_precision() {
    let exact = |seconds: u64| Entry {
        modified: Some(
            SystemTime::UNIX_EPOCH
                + Duration::from_millis(1_700_000_000_000 + seconds * 1000 + 250),
        ),
        ..file("a.txt", 5, 0)
    };
    let listed = |seconds: u64| Entry {
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
        ..file("a.txt", 5, 0)
    };
    let options = CompareOptions::default();
    let minute = 1_700_000_040;
    assert_eq!(
        options.status(Some(&exact(40 + 59)), Some(&listed(minute))),
        CompareStatus::Equal
    );
    assert_eq!(
        options.status(Some(&exact(40 + 61)), Some(&listed(minute))),
        CompareStatus::NewerLeft
    );
    let day = 1_699_920_000;
    assert_eq!(
        options.status(Some(&listed(day)), Some(&exact(3600))),
        CompareStatus::Equal
    );
    assert_eq!(
        options.status(Some(&exact(10)), Some(&exact(0))),
        CompareStatus::NewerLeft
    );
}

#[test]
fn newer_times_on_sides_without_modification_times_count_only_with_other_sizes() {
    let left = [
        file("edited.txt", 5, 900),
        file("grown.txt", 6, 0),
        file("same.txt", 5, 0),
    ];
    let right = [
        file("edited.txt", 5, 500),
        file("grown.txt", 5, 500),
        file("same.txt", 5, 500),
    ];
    let options = CompareOptions::default().with_modified_support(true, false);
    assert!(options.ignores_modified(Side::Right));
    assert!(!options.ignores_modified(Side::Left));
    assert_eq!(
        statuses(&compare_entries("", &left, &right, &options)),
        [
            ("edited.txt", CompareStatus::NewerLeft),
            ("grown.txt", CompareStatus::NewerRight),
            ("same.txt", CompareStatus::Equal),
        ]
    );
    assert_eq!(
        statuses(&compare_entries(
            "",
            &left,
            &right,
            &CompareOptions::default()
        )),
        [
            ("edited.txt", CompareStatus::NewerLeft),
            ("grown.txt", CompareStatus::NewerRight),
            ("same.txt", CompareStatus::NewerRight),
        ]
    );
    let size_only = CompareOptions {
        size_only: true,
        ..options
    };
    assert!(!size_only.ignores_modified(Side::Right));
}

#[test]
fn only_sync_targets_without_modification_times_ignore_newer_times() {
    let mirror = |direction| options(direction, SyncMode::Mirror, false);
    let to_right = mirror(SyncDirection::LeftToRight).with_modified_support(false, false);
    assert!(to_right.compare.left_keeps_modified);
    assert!(!to_right.compare.right_keeps_modified);
    assert_eq!(to_right.targets_ignoring_modified(), [Side::Right]);
    let to_left = mirror(SyncDirection::RightToLeft).with_modified_support(true, false);
    assert!(to_left.compare.right_keeps_modified);
    assert!(to_left.targets_ignoring_modified().is_empty());
    let both = mirror(SyncDirection::Both).with_modified_support(true, false);
    assert!(both.compare.left_keeps_modified);
    assert!(!both.compare.right_keeps_modified);
    assert_eq!(both.targets_ignoring_modified(), [Side::Right]);
    let neither = mirror(SyncDirection::Both).with_modified_support(false, false);
    assert_eq!(
        neither.targets_ignoring_modified(),
        [Side::Left, Side::Right]
    );
}

#[tokio::test]
async fn syncing_both_ways_with_targets_without_modification_times_is_repeatable() {
    let left = MemoryFileSystem::default().with(
        "/l",
        vec![
            file("edited.txt", 4, 900),
            file("grown.txt", 4, 0),
            file("same.txt", 4, 0),
        ],
    );
    let right = MemoryFileSystem::default().with_upload_times().with(
        "/r",
        vec![
            file("edited.txt", 4, 500),
            file("grown.txt", 5, 500),
            file("same.txt", 4, 500),
        ],
    );
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = SyncEndpoint::new(Arc::new(right), "/r");
    let both = options(SyncDirection::Both, SyncMode::Update, false);
    let planned = plan(&left, &right, &both).await.expect("planning failed");
    assert_eq!(
        planned.actions,
        [
            SyncAction::Copy {
                from: Side::Left,
                path: "edited.txt".to_string(),
                size: 4,
                modified: Some(at(900)),
                case_clash: false
            },
            SyncAction::Copy {
                from: Side::Right,
                path: "grown.txt".to_string(),
                size: 5,
                modified: Some(at(500)),
                case_clash: false
            }
        ]
    );
    // Between two such servers each run would otherwise copy the files back the other way.
    let uploaded = |folder: &str, seconds: [u64; 2]| {
        let entries = ["a.txt", "b.txt"]
            .into_iter()
            .zip(seconds)
            .map(|(name, seconds)| file(name, 4, seconds))
            .collect();
        let file_system = MemoryFileSystem::default()
            .with_upload_times()
            .with(folder, entries);
        SyncEndpoint::new(Arc::new(file_system), folder)
    };
    let left = uploaded("/l", [500, 900]);
    let right = uploaded("/r", [900, 500]);
    let planned = plan(&left, &right, &both).await.expect("planning failed");
    assert!(planned.is_empty(), "{:?}", planned.actions);
}

#[tokio::test]
async fn mirroring_to_targets_without_modification_times_is_repeatable() {
    let left = MemoryFileSystem::default().with(
        "/l",
        vec![file("old.txt", 4, 0), file("edited.txt", 4, 900)],
    );
    let right = MemoryFileSystem::default().with_upload_times().with(
        "/r",
        vec![file("old.txt", 4, 500), file("edited.txt", 4, 500)],
    );
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = SyncEndpoint::new(Arc::new(right), "/r");
    let mirror = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);
    let planned = plan(&left, &right, &mirror).await.expect("planning failed");
    assert_eq!(
        planned.actions,
        [SyncAction::Copy {
            from: Side::Left,
            path: "edited.txt".to_string(),
            size: 4,
            modified: Some(at(900)),

            case_clash: false
        }]
    );
    let compared = compare(
        &left,
        &right,
        &CompareOptions::default().for_endpoints(&left, &right),
    )
    .await
    .expect("comparing failed");
    assert_eq!(
        statuses(&compared),
        [
            ("edited.txt", CompareStatus::NewerLeft),
            ("old.txt", CompareStatus::Equal),
        ]
    );
    let backwards = options(SyncDirection::RightToLeft, SyncMode::Mirror, false);
    let planned = plan(&left, &right, &backwards)
        .await
        .expect("planning failed");
    assert_eq!(planned.summary().to_left, 2);
}

#[test]
fn size_only_ignores_times() {
    let left = [file("a.txt", 5, 0), file("b.txt", 6, 0)];
    let right = [file("a.txt", 5, 500), file("b.txt", 7, 500)];
    let options = CompareOptions {
        size_only: true,
        ..CompareOptions::default()
    };
    assert_eq!(
        statuses(&compare_entries("", &left, &right, &options)),
        [
            ("a.txt", CompareStatus::Equal),
            ("b.txt", CompareStatus::SizeDiffers)
        ]
    );
    let unknown = Entry {
        modified: None,
        ..file("a.txt", 9, 0)
    };
    assert_eq!(
        compare_entries("", &[unknown], &right, &CompareOptions::default())[0].status,
        CompareStatus::SizeDiffers
    );
}

#[test]
fn missing_entries_kinds_hidden_files_and_exclusions() {
    let left = [
        folder("docs"),
        file("only-left.txt", 1, 0),
        file("clash", 1, 0),
        file(".hidden", 1, 0),
        file("cache.tmp", 1, 0),
    ];
    let right = [
        folder("clash"),
        file("only-right.txt", 1, 0),
        folder("docs"),
    ];
    let options = CompareOptions {
        skip_hidden: true,
        exclude: Pattern::parse_list("*.tmp"),
        ..CompareOptions::default()
    };
    assert_eq!(
        statuses(&compare_entries("sub", &left, &right, &options)),
        [
            ("sub/docs", CompareStatus::Equal),
            ("sub/clash", CompareStatus::KindDiffers),
            ("sub/only-left.txt", CompareStatus::OnlyLeft),
            ("sub/only-right.txt", CompareStatus::OnlyRight),
        ]
    );
    let by_path = CompareOptions {
        exclude: Pattern::parse_list("sub/only-*"),
        ..CompareOptions::default()
    };
    assert_eq!(
        compare_entries("sub", &left, &right, &by_path).len(),
        4,
        "paths with a slash are matched against the whole path"
    );
}

#[tokio::test]
async fn unsafe_names_are_reported_and_never_resolved() {
    let directory = temporary_directory("sync", "unsafe");
    let target = directory.join("data").join("sub");
    std::fs::create_dir_all(&target).expect("creating failed");
    let left = MemoryFileSystem::default().with(
        "/l",
        vec![
            file("good.txt", 4, 0),
            folder(".."),
            folder("."),
            folder(""),
            file("../dotdot.txt", 1, 0),
            file("..\\escape.txt", 1, 0),
            file("a:b", 1, 0),
        ],
    );
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = local(&target);
    let options = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);
    let plan = plan(&left, &right, &options)
        .await
        .expect("planning failed");

    let mut rejected = plan.rejected.clone();
    rejected.sort();
    let mut expected = vec!["", ".", "..", "../dotdot.txt"];
    if cfg!(windows) {
        expected.extend(["..\\escape.txt", "a:b"]);
    }
    expected.sort_unstable();
    assert_eq!(rejected, expected);
    assert_eq!(plan.summary().rejected, expected.len());
    let copied: Vec<&str> = plan
        .actions
        .iter()
        .filter_map(|action| match action {
            SyncAction::Copy { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    let mut wanted = vec!["good.txt"];
    if !cfg!(windows) {
        wanted.extend(["..\\escape.txt", "a:b"]);
    }
    wanted.sort_unstable();
    let mut copied = copied;
    copied.sort_unstable();
    assert_eq!(copied, wanted);

    for relative in ["..", "../x", "sub/../../x", "./x"] {
        let error = right
            .resolve(relative)
            .expect_err("an escaping path resolved");
        assert_eq!(error.kind(), ErrorKind::InvalidName, "{relative}");
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test]
async fn fake_trees_compare_recursively() {
    let left = MemoryFileSystem::default()
        .with(
            "/l",
            vec![folder("both"), folder("new"), file("top.txt", 3, 0)],
        )
        .with("/l/both", vec![file("inner.txt", 4, 50)])
        .with("/l/new", vec![file("deep.txt", 1, 0)]);
    let right = MemoryFileSystem::default()
        .with("/r", vec![folder("both"), file("top.txt", 3, 0)])
        .with("/r/both", vec![file("inner.txt", 4, 0)]);
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = SyncEndpoint::new(Arc::new(right), "/r");
    let flat = compare(&left, &right, &CompareOptions::default())
        .await
        .expect("comparing failed");
    assert_eq!(flat.len(), 3);
    let options = CompareOptions {
        recursive: true,
        ..CompareOptions::default()
    };
    let tree = compare(&left, &right, &options)
        .await
        .expect("comparing failed");
    assert_eq!(
        statuses(&tree),
        [
            ("both", CompareStatus::Equal),
            ("both/inner.txt", CompareStatus::NewerLeft),
            ("new", CompareStatus::OnlyLeft),
            ("new/deep.txt", CompareStatus::OnlyLeft),
            ("top.txt", CompareStatus::Equal),
        ]
    );
    assert_eq!(
        left.resolve("both/inner.txt").as_deref(),
        Ok("/l/both/inner.txt")
    );

    let refined = refine(
        &tree,
        &CompareOptions {
            recursive: true,
            size_only: true,
            exclude: Pattern::parse_list("new"),
            ..CompareOptions::default()
        },
    );
    assert_eq!(
        statuses(&refined),
        [
            ("both", CompareStatus::Equal),
            ("both/inner.txt", CompareStatus::Equal),
            ("top.txt", CompareStatus::Equal),
        ]
    );
    assert_eq!(refine(&tree, &CompareOptions::default()).len(), 3);
}

#[tokio::test]
async fn unreadable_subfolders_are_reported_and_left_alone() {
    let left = MemoryFileSystem::default()
        .with("/l", vec![folder("locked"), file("top.txt", 3, 50)])
        .locked("/l/locked");
    let right = MemoryFileSystem::default()
        .with("/r", vec![folder("locked"), file("top.txt", 3, 0)])
        .with("/r/locked", vec![file("kept.txt", 1, 0)]);
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = SyncEndpoint::new(Arc::new(right), "/r");
    let sync = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);

    let tree = compare(&left, &right, &sync.compare)
        .await
        .expect("comparing failed");
    assert_eq!(
        statuses(&tree),
        [
            ("locked", CompareStatus::Unreadable),
            ("top.txt", CompareStatus::NewerLeft),
        ]
    );
    assert_eq!(statuses(&refine(&tree, &sync.compare)), statuses(&tree));

    let plan = build_plan(&tree, &sync);
    assert_eq!(plan.unreadable, ["locked"]);
    assert_eq!(plan.summary().unreadable, 1);
    assert!(plan.actions.iter().all(|action| !matches!(
        action,
        SyncAction::Delete { .. } | SyncAction::CreateDirectory { .. }
    )));
    assert_eq!(plan.actions.len(), 1);

    let locked_root = SyncEndpoint::new(Arc::new(MemoryFileSystem::default().locked("/l")), "/l");
    let error = compare(&locked_root, &right, &sync.compare)
        .await
        .expect_err("compared");
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

// Names that differ only in case

#[tokio::test]
async fn names_that_differ_only_in_case_ask_and_run_one_after_another() {
    let entries = vec![
        compared("Report.txt", CompareStatus::OnlyLeft, false),
        compared("report.txt", CompareStatus::OnlyRight, false),
        compared("Docs/a.txt", CompareStatus::OnlyLeft, false),
        compared("docs/a.txt", CompareStatus::OnlyLeft, false),
        compared("plain.txt", CompareStatus::OnlyLeft, false),
    ];
    let clashes = |plan: &SyncPlan| -> Vec<(String, bool)> {
        plan.actions
            .iter()
            .filter_map(|action| match action {
                SyncAction::Copy {
                    path, case_clash, ..
                } => Some((path.clone(), *case_clash)),
                _ => None,
            })
            .collect()
    };
    let one_way = build_plan(
        &entries,
        &options(SyncDirection::LeftToRight, SyncMode::Update, false),
    );
    assert_eq!(
        clashes(&one_way),
        [
            ("Report.txt".to_string(), true),
            ("Docs/a.txt".to_string(), true),
            ("docs/a.txt".to_string(), true),
            ("plain.txt".to_string(), false),
        ]
    );
    let both = build_plan(
        &entries,
        &options(SyncDirection::Both, SyncMode::Update, false),
    );
    assert!(clashes(&both).contains(&("report.txt".to_string(), true)));

    let endpoint = |path: &str| SyncEndpoint::new(Arc::new(CaseFileSystem::default()), path);
    let (left, right) = (endpoint("/l"), endpoint("/r"));
    let queue = TransferQueue::new(4);
    let jobs = execute_plan(&one_way, &left, &right, &queue)
        .await
        .expect("queueing failed");
    let states = queue.job_states();
    let policies: Vec<Option<ConflictPolicy>> = states.iter().map(|state| state.policy).collect();
    assert_eq!(
        policies,
        [
            Some(ConflictPolicy::Ask),
            Some(ConflictPolicy::Ask),
            Some(ConflictPolicy::Ask),
            Some(ConflictPolicy::Overwrite),
        ]
    );
    assert_eq!(jobs.len(), 4);
    let key = |path: &str| clash_key(&left, &right, path);
    assert_eq!(key("Docs/a.txt"), key("docs/a.txt"));
    assert_ne!(key("Docs/a.txt"), key("Report.txt"));
}

async fn run_case_clash(right: &Arc<CaseFileSystem>) -> Vec<Conflict> {
    run_clash(
        &[("/l/Report.txt", "upper"), ("/l/report.txt", "lower")],
        right,
    )
    .await
}

async fn run_clash(files: &[(&str, &str)], right: &Arc<CaseFileSystem>) -> Vec<Conflict> {
    let left = CaseFileSystem::new(false, files);
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let right = SyncEndpoint::new(Arc::clone(right) as Arc<dyn FileSystem>, "/r");
    let plan = plan(
        &left,
        &right,
        &options(SyncDirection::LeftToRight, SyncMode::Update, false),
    )
    .await
    .expect("planning failed");
    let queue = TransferQueue::new(2);
    let mut events = queue.subscribe();
    tokio::spawn(queue.clone().drive());
    let jobs = execute_plan(&plan, &left, &right, &queue)
        .await
        .expect("queueing failed");
    let mut conflicts = Vec::new();
    let mut finished = Vec::new();
    timeout(Duration::from_secs(20), async {
        while finished.len() < jobs.len() {
            match events.recv().await.expect("the queue stopped") {
                TransferEvent::Conflict(conflict) => {
                    let running = queue
                        .snapshots()
                        .iter()
                        .filter(|job| job.status.is_active())
                        .count();
                    assert_eq!(running, 1, "the copies ran at the same time");
                    queue.decide(conflict.job, ConflictDecision::Skip, false);
                    conflicts.push(conflict);
                }
                TransferEvent::Updated(snapshot)
                    if snapshot.status.is_finished() && !finished.contains(&snapshot.id) =>
                {
                    assert_eq!(snapshot.status, JobStatus::Completed, "{snapshot:?}");
                    finished.push(snapshot.id);
                }
                _ => {}
            }
        }
    })
    .await
    .expect("timed out");
    conflicts
}

#[tokio::test(flavor = "multi_thread")]
async fn targets_that_ignore_case_ask_before_the_second_spelling() {
    let right = Arc::new(CaseFileSystem::new(true, &[]).with_folder("/r"));
    let conflicts = run_case_clash(&right).await;
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let contents = right.contents();
    assert_eq!(contents.len(), 1, "{contents:?}");
    let (kept, content) = &contents[0];
    let conflict = &conflicts[0];
    assert_eq!(
        conflict.existing_name,
        Some(ExistingName::DiffersInCase(
            kept.trim_start_matches("/r/").to_string()
        ))
    );
    assert!(conflict.target_path.eq_ignore_ascii_case(kept));
    assert_ne!(&conflict.target_path, kept);
    let expected = if kept.ends_with("Report.txt") {
        "upper"
    } else {
        "lower"
    };
    assert_eq!(content, expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_in_another_spelling_are_named_with_the_whole_path() {
    let right = Arc::new(CaseFileSystem::new(true, &[]).with_folder("/r"));
    let conflicts = run_clash(
        &[("/l/Docs/a.txt", "upper"), ("/l/docs/a.txt", "lower")],
        &right,
    )
    .await;
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let contents = right.contents();
    assert_eq!(contents.len(), 1, "{contents:?}");
    let (kept, _) = &contents[0];
    assert_eq!(
        conflicts[0].existing_name,
        Some(ExistingName::DiffersInCase(kept.clone()))
    );
    assert_ne!(&conflicts[0].target_path, kept);
}

#[tokio::test(flavor = "multi_thread")]
async fn targets_that_tell_case_apart_get_both_spellings() {
    let right = Arc::new(CaseFileSystem::new(false, &[]).with_folder("/r"));
    assert!(run_case_clash(&right).await.is_empty());
    assert_eq!(
        right.contents(),
        [
            ("/r/Report.txt".to_string(), "upper".to_string()),
            ("/r/report.txt".to_string(), "lower".to_string()),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_answer_for_all_covers_the_clashes_of_the_same_sync() {
    let left = CaseFileSystem::new(
        false,
        &[
            ("/l/Report.txt", "upper"),
            ("/l/report.txt", "lower"),
            ("/l/Notes.txt", "upper"),
            ("/l/notes.txt", "lower"),
        ],
    );
    let left = SyncEndpoint::new(Arc::new(left), "/l");
    let target = Arc::new(CaseFileSystem::new(true, &[]).with_folder("/r"));
    let right = SyncEndpoint::new(Arc::clone(&target) as Arc<dyn FileSystem>, "/r");
    let plan = plan(
        &left,
        &right,
        &options(SyncDirection::LeftToRight, SyncMode::Update, false),
    )
    .await
    .expect("planning failed");
    let queue = TransferQueue::new(1);
    let mut events = queue.subscribe();
    tokio::spawn(queue.clone().drive());
    let jobs = execute_plan(&plan, &left, &right, &queue)
        .await
        .expect("queueing failed");
    let mut conflicts = Vec::new();
    let mut finished = Vec::new();
    timeout(Duration::from_secs(20), async {
        while finished.len() < jobs.len() {
            match events.recv().await.expect("the queue stopped") {
                TransferEvent::Conflict(conflict) => {
                    queue.decide(conflict.job, ConflictDecision::Skip, true);
                    conflicts.push(conflict);
                }
                TransferEvent::Updated(snapshot)
                    if snapshot.status.is_finished() && !finished.contains(&snapshot.id) =>
                {
                    assert_eq!(snapshot.status, JobStatus::Completed, "{snapshot:?}");
                    finished.push(snapshot.id);
                }
                _ => {}
            }
        }
    })
    .await
    .expect("timed out");
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(target.contents().len(), 2, "{:?}", target.contents());
    assert_eq!(queue.policy(), ConflictPolicy::Ask);
}

// Planning

fn sample() -> Vec<ComparedEntry> {
    vec![
        compared("new", CompareStatus::OnlyLeft, true),
        compared("new/a.txt", CompareStatus::OnlyLeft, false),
        compared("extra", CompareStatus::OnlyRight, true),
        compared("extra/b.txt", CompareStatus::OnlyRight, false),
        compared("left-newer.txt", CompareStatus::NewerLeft, false),
        compared("right-newer.txt", CompareStatus::NewerRight, false),
        compared("size.txt", CompareStatus::SizeDiffers, false),
        compared("clash", CompareStatus::KindDiffers, false),
        compared("same.txt", CompareStatus::Equal, false),
    ]
}

#[test]
fn update_copies_new_and_newer_files_only() {
    let plan = build_plan(
        &sample(),
        &options(SyncDirection::LeftToRight, SyncMode::Update, true),
    );
    assert_eq!(
        plan.actions,
        [
            SyncAction::CreateDirectory {
                side: Side::Right,
                path: "new".to_string()
            },
            SyncAction::Copy {
                from: Side::Left,
                path: "new/a.txt".to_string(),
                size: 10,
                modified: Some(at(0)),

                case_clash: false
            },
            SyncAction::Copy {
                from: Side::Left,
                path: "left-newer.txt".to_string(),
                size: 10,
                modified: Some(at(0)),

                case_clash: false
            },
            SyncAction::Copy {
                from: Side::Left,
                path: "size.txt".to_string(),
                size: 10,
                modified: Some(at(0)),

                case_clash: false
            },
        ]
    );
    assert_eq!(plan.conflicts, ["clash"]);
    assert!(!plan.has_deletions());
}

#[test]
fn mirror_overwrites_newer_targets_and_deletes_only_when_asked() {
    let keep = build_plan(
        &sample(),
        &options(SyncDirection::LeftToRight, SyncMode::Mirror, false),
    );
    assert!(!keep.has_deletions());
    assert!(keep.actions.contains(&SyncAction::Copy {
        from: Side::Left,
        path: "right-newer.txt".to_string(),
        size: 10,
        modified: Some(at(0)),

        case_clash: false
    }));

    let plan = build_plan(
        &sample(),
        &options(SyncDirection::LeftToRight, SyncMode::Mirror, true),
    );
    assert_eq!(
        plan.actions[..2],
        [
            SyncAction::Delete {
                side: Side::Right,
                path: "extra/b.txt".to_string(),
                is_directory: false
            },
            SyncAction::Delete {
                side: Side::Right,
                path: "extra".to_string(),
                is_directory: true
            },
        ]
    );
    let summary = plan.summary();
    assert_eq!(summary.to_right, 4);
    assert_eq!(summary.to_left, 0);
    assert_eq!(summary.bytes_to_right, 40);
    assert_eq!(summary.deletions, 2);
    assert_eq!(summary.directories, 1);
    assert_eq!(summary.conflicts, 1);
}

#[test]
fn right_to_left_mirrors_the_rules() {
    let plan = build_plan(
        &sample(),
        &options(SyncDirection::RightToLeft, SyncMode::Mirror, true),
    );
    let summary = plan.summary();
    assert_eq!(summary.to_left, 4);
    assert_eq!(summary.to_right, 0);
    assert!(plan.actions.contains(&SyncAction::Delete {
        side: Side::Left,
        path: "new/a.txt".to_string(),
        is_directory: false
    }));
    assert!(plan.actions.contains(&SyncAction::CreateDirectory {
        side: Side::Left,
        path: "extra".to_string()
    }));
}

#[test]
fn both_ways_lets_the_newer_file_win_and_never_deletes() {
    let plan = build_plan(
        &sample(),
        &options(SyncDirection::Both, SyncMode::Mirror, true),
    );
    assert!(!plan.has_deletions());
    assert!(plan.actions.contains(&SyncAction::Copy {
        from: Side::Right,
        path: "right-newer.txt".to_string(),
        size: 10,
        modified: Some(at(0)),

        case_clash: false
    }));
    assert!(plan.actions.contains(&SyncAction::Copy {
        from: Side::Left,
        path: "left-newer.txt".to_string(),
        size: 10,
        modified: Some(at(0)),

        case_clash: false
    }));
    assert_eq!(plan.conflicts, ["size.txt", "clash"]);
    let summary = plan.summary();
    assert_eq!((summary.to_right, summary.to_left), (2, 2));
    assert_eq!(summary.directories, 2);
}

#[test]
fn flat_plans_leave_folders_alone() {
    let mut options = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);
    options.compare.recursive = false;
    let entries = [
        compared("new", CompareStatus::OnlyLeft, true),
        compared("extra", CompareStatus::OnlyRight, true),
        compared("a.txt", CompareStatus::OnlyLeft, false),
    ];
    let plan = build_plan(&entries, &options);
    assert_eq!(plan.actions.len(), 1);
    assert!(build_plan(&[], &options).is_empty());
}

#[test]
fn links_to_folders_are_deleted_as_links() {
    let mut link = compared("link", CompareStatus::OnlyRight, true);
    if let Some(entry) = link.right.as_mut() {
        entry.is_link = true;
    }
    let entries = [compared("extra", CompareStatus::OnlyRight, true), link];
    let plan = build_plan(
        &entries,
        &options(SyncDirection::LeftToRight, SyncMode::Mirror, true),
    );
    assert_eq!(
        plan.actions,
        [
            SyncAction::Delete {
                side: Side::Right,
                path: "link".to_string(),
                is_directory: false
            },
            SyncAction::Delete {
                side: Side::Right,
                path: "extra".to_string(),
                is_directory: true
            },
        ]
    );
}

// Running

#[tokio::test(flavor = "multi_thread")]
async fn plans_run_through_the_queue_and_keep_times() {
    let directory = temporary_directory("sync", "run");
    let left = directory.join("left");
    let right = directory.join("right");
    write(&left.join("new/deep/a.txt"), b"alpha", 10);
    write(&left.join("changed.txt"), b"new content", 500);
    write(&right.join("changed.txt"), b"old", 100);
    write(&left.join("same.txt"), b"same", 100);
    write(&right.join("same.txt"), b"same", 100);
    write(&right.join("extra/old.txt"), b"x", 0);
    write(&right.join("extra.log"), b"x", 0);
    write(&left.join("skip.tmp"), b"x", 0);
    let (left, right) = (local(&left), local(&right));
    let mut options = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);
    options.compare.exclude = Pattern::parse_list("*.tmp");

    let plan = plan(&left, &right, &options)
        .await
        .expect("planning failed");
    let summary = plan.summary();
    assert_eq!(summary.to_right, 2);
    assert_eq!(summary.deletions, 3);
    assert_eq!(summary.directories, 2);

    let queue = TransferQueue::default();
    let mut events = queue.subscribe();
    tokio::spawn(queue.clone().drive());
    let jobs = execute_plan(&plan, &left, &right, &queue)
        .await
        .expect("running failed");
    assert_eq!(jobs.len(), 2);
    wait_for_jobs(&mut events, &jobs).await;

    let root = directory.join("right");
    assert_eq!(
        std::fs::read(root.join("new/deep/a.txt")).expect("reading failed"),
        b"alpha"
    );
    assert_eq!(
        std::fs::read(root.join("changed.txt")).expect("reading failed"),
        b"new content"
    );
    assert!(!root.join("extra").exists());
    assert!(!root.join("extra.log").exists());
    assert!(!root.join("skip.tmp").exists());
    assert_eq!(
        std::fs::metadata(root.join("changed.txt"))
            .and_then(|metadata| metadata.modified())
            .expect("reading the time failed"),
        at(500)
    );
    let again = compare(&left, &right, &options.compare)
        .await
        .expect("comparing failed");
    assert!(
        again.iter().all(|entry| !entry.status.is_difference()),
        "{again:?}"
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn both_ways_exchanges_files() {
    let directory = temporary_directory("sync", "both");
    let left = directory.join("left");
    let right = directory.join("right");
    write(&left.join("from-left.txt"), b"L", 0);
    write(&right.join("from-right.txt"), b"R", 0);
    write(&left.join("shared.txt"), b"old", 100);
    write(&right.join("shared.txt"), b"newer", 900);
    let (left, right) = (local(&left), local(&right));
    let options = options(SyncDirection::Both, SyncMode::Update, false);
    let plan = plan(&left, &right, &options)
        .await
        .expect("planning failed");
    let queue = TransferQueue::default();
    let mut events = queue.subscribe();
    tokio::spawn(queue.clone().drive());
    let jobs = execute_plan(&plan, &left, &right, &queue)
        .await
        .expect("running failed");
    wait_for_jobs(&mut events, &jobs).await;
    assert_eq!(
        std::fs::read(directory.join("left/shared.txt")).expect("reading failed"),
        b"newer"
    );
    assert!(directory.join("left/from-right.txt").is_file());
    assert!(directory.join("right/from-left.txt").is_file());
    let again = compare(&left, &right, &options.compare)
        .await
        .expect("comparing failed");
    assert!(again.iter().all(|entry| !entry.status.is_difference()));
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn mirroring_removes_links_to_folders_but_not_their_targets() {
    let directory = temporary_directory("sync", "folder-links");
    let left = directory.join("left");
    let right = directory.join("right");
    let outside = directory.join("outside");
    write(&left.join("kept.txt"), b"x", 0);
    write(&right.join("kept.txt"), b"x", 0);
    write(&outside.join("linked.txt"), b"linked", 0);
    link_folder(&outside, &right.join("link"));
    let (left, right) = (local(&left), local(&right));
    let options = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);

    let plan = plan(&left, &right, &options)
        .await
        .expect("planning failed");
    assert_eq!(plan.summary().deletions, 1);
    let queue = TransferQueue::default();
    let jobs = execute_plan(&plan, &left, &right, &queue)
        .await
        .expect("running failed");
    assert!(jobs.is_empty());

    assert!(std::fs::symlink_metadata(directory.join("right/link")).is_err());
    assert_eq!(
        std::fs::read(outside.join("linked.txt")).expect("reading failed"),
        b"linked"
    );
    let again = compare(&left, &right, &options.compare)
        .await
        .expect("comparing failed");
    assert!(again.iter().all(|entry| !entry.status.is_difference()));
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Folders inside each other

fn separate(a: &SyncEndpoint, b: &SyncEndpoint) -> bool {
    match check_separate_folders(a, b) {
        Ok(()) => true,
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::Other);
            assert!(error.detail().contains(&a.path), "{error:?}");
            assert!(error.detail().contains(&b.path), "{error:?}");
            false
        }
    }
}

#[test]
fn local_folders_must_not_lie_inside_each_other() {
    let base = std::env::temp_dir().join("hoplix-sync-separate");
    let site = local(&base.join("site"));
    assert!(!separate(&site, &local(&base.join("site").join("public"))));
    assert!(!separate(&local(&base.join("site").join("public")), &site));
    assert!(!separate(&site, &local(&base)));
    assert!(!separate(
        &site,
        &local(&base.join("site").join("public").join(".."))
    ));
    assert!(!separate(&site, &local(&base.join("site").join("."))));
    assert!(separate(&site, &local(&base.join("site2"))));
    assert!(separate(&site, &local(&base.join("other").join("site"))));
    assert_eq!(
        separate(&site, &local(&base.join("SITE").join("public"))),
        !cfg!(any(windows, target_os = "macos"))
    );
    let current = std::env::current_dir().expect("no current folder");
    let relative = SyncEndpoint::new(Arc::new(LocalFileSystem), ".");
    assert!(!separate(&relative, &local(&current.join("sub"))));
}

#[test]
fn folders_on_one_server_must_not_lie_inside_each_other() {
    let on = |server: &str, path: &str| {
        SyncEndpoint::new(Arc::new(MemoryFileSystem::default().on(server)), path)
    };
    let site = on("demo@files.example.test", "/var/www");
    // Separate connections to one server reach the same folders.
    assert!(!separate(
        &site,
        &on("demo@files.example.test", "/var/www/public")
    ));
    assert!(!separate(
        &on("demo@files.example.test", "/var/www/public/"),
        &site
    ));
    assert!(!separate(&site, &on("demo@files.example.test", "/")));
    assert!(!separate(
        &site,
        &on("Demo@Files.Example.Test", "/Var/WWW/./public/..")
    ));
    assert!(!separate(
        &on("demo@files.example.test", "/Dateien/Übersicht"),
        &on("demo@files.example.test", "/dateien/übersicht/alt")
    ));
    assert!(separate(&site, &on("demo@files.example.test", "/var/www2")));
    assert!(separate(&site, &on("demo@files.example.test", "/var/web")));
    assert!(separate(
        &site,
        &on("demo@other.example.test", "/var/www/public")
    ));
    let local_folder = SyncEndpoint::new(Arc::new(MemoryFileSystem::default()), "/var/www/public");
    assert!(separate(&site, &local_folder));
}

#[tokio::test(flavor = "multi_thread")]
async fn mirroring_into_a_folder_around_the_source_deletes_nothing() {
    let directory = temporary_directory("sync", "nested");
    let site = directory.join("site");
    write(&site.join("index.html"), b"index", 0);
    write(&site.join("public/app.js"), b"app", 0);
    let (outer, inner) = (local(&site), local(&site.join("public")));
    let mirror = options(SyncDirection::LeftToRight, SyncMode::Mirror, true);
    // Comparing only reads, but the plan from it would delete the source with the rest.
    let entries = compare(&inner, &outer, &mirror.compare)
        .await
        .expect("comparing failed");
    let dangerous = build_plan(&entries, &mirror);
    assert!(dangerous.actions.iter().any(|action| matches!(
        action,
        SyncAction::Delete { path, .. } if path == "public"
    )));

    for (left, right) in [(&inner, &outer), (&outer, &inner), (&outer, &outer)] {
        let error = plan(left, right, &mirror).await.expect_err("planned");
        assert_eq!(error.kind(), ErrorKind::Other);
    }
    let queue = TransferQueue::default();
    let error = execute_plan(&dangerous, &inner, &outer, &queue)
        .await
        .expect_err("ran");
    assert_eq!(error.kind(), ErrorKind::Other);
    assert!(site.join("index.html").is_file());
    assert!(site.join("public/app.js").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}
