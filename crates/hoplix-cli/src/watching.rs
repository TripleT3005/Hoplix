use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hoplix_core::{
    ConflictPolicy, DEFAULT_PARALLELISM, JobId, JobOptions, JobStatus, LocalFileSystem, Pattern,
    SyncAction, SyncDirection, SyncEndpoint, SyncMode, SyncOptions, TransferEvent, TransferQueue,
    WatchChange, WatchOptions, Watcher, is_same_file, is_same_or_inside, shown_name,
};

use crate::arguments::Options;
use crate::sync::{plan_summary, warn_skipped, warn_unreadable};
use crate::transfers::{answer_conflict, queue_for, report_verification};
use crate::{Opened, describe};

// Watching

fn watch_options(recursive: bool, options: &Options) -> WatchOptions {
    let defaults = WatchOptions::default();
    WatchOptions {
        recursive,
        delete: options.delete,
        exclude: if options.exclude.is_empty() {
            defaults.exclude
        } else {
            options
                .exclude
                .iter()
                .flat_map(|text| Pattern::parse_list(text))
                .collect()
        },
        ..defaults
    }
}

async fn scan_folder(root: &Path, options: &WatchOptions) -> Result<hoplix_core::Snapshot, String> {
    let (root, options) = (root.to_path_buf(), options.clone());
    let shown = shown_name(&root.display().to_string()).into_owned();
    tokio::task::spawn_blocking(move || hoplix_core::scan(&root, &options))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{shown}: {error}"))
}

fn change_line(change: &WatchChange) -> Option<String> {
    match change {
        WatchChange::CreateDirectory(path) => Some(path_line("created", path, "/")),
        WatchChange::Delete { path, is_directory } => Some(path_line(
            "deleted",
            path,
            if *is_directory { "/" } else { "" },
        )),
        WatchChange::Upload { .. } => None,
    }
}

// Names in a watched folder can come from others (a synced or downloaded folder), and Linux and
// macOS allow control characters in them.
fn path_line(label: &str, path: &str, suffix: &str) -> String {
    format!("{label:<9} {}{suffix}", shown_name(path))
}

async fn initial_uploads(
    local: &SyncEndpoint,
    remote: &SyncEndpoint,
    options: &WatchOptions,
    queue: &TransferQueue,
) -> Result<Vec<(JobId, String)>, String> {
    let sync_options = SyncOptions {
        compare: options.compare_options(),
        direction: SyncDirection::LeftToRight,
        mode: SyncMode::Update,
        delete_extra: false,
    }
    .for_endpoints(local, remote);
    let plan = hoplix_core::plan(local, remote, &sync_options)
        .await
        .map_err(describe)?;
    for path in &plan.rejected {
        warn_skipped(path);
    }
    for path in &plan.unreadable {
        warn_unreadable(path);
    }
    println!("{}", plan_summary(&plan));
    let copies: Vec<String> = plan
        .actions
        .iter()
        .filter_map(|action| match action {
            SyncAction::Copy { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    let ids = hoplix_core::execute_plan(&plan, local, remote, queue)
        .await
        .map_err(describe)?;
    Ok(ids.into_iter().zip(copies).collect())
}

pub(crate) fn check_local_folder(local: &str) -> Result<(), String> {
    if Path::new(local).is_dir() {
        Ok(())
    } else {
        Err(format!("{} is not a folder", shown_name(local)))
    }
}

// Uploading into the watched folder would replace each file with itself, and with `-r` a copy
// inside the watched folder would be uploaded again, one level deeper each time.
async fn check_target_outside(local: &str, target: &Opened, recursive: bool) -> Result<(), String> {
    let remote = target.file_system.as_ref();
    let inside = if recursive {
        is_same_or_inside(&LocalFileSystem, local, remote, &target.path).await
    } else {
        is_same_file(&LocalFileSystem, local, remote, &target.path).await
    };
    if inside {
        return Err(format!(
            "{} is the watched folder or inside it",
            shown_name(&target.path)
        ));
    }
    Ok(())
}

fn start_line(local: &str, remote: &str, interval: Duration) -> String {
    format!(
        "watching {} for {} every {} s, press Ctrl+C to stop",
        shown_name(local),
        shown_name(remote),
        interval.as_secs()
    )
}

pub(crate) async fn watch(
    local: &str,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    check_local_folder(local)?;
    check_target_outside(local, target, recursive).await?;
    let root = PathBuf::from(local);
    let local_endpoint = SyncEndpoint::new(Arc::new(LocalFileSystem), local.to_string());
    let remote = SyncEndpoint::new(Arc::clone(&target.file_system), target.path.clone());
    hoplix_core::prepare_target(&remote)
        .await
        .map_err(describe)?;
    let watch_options = watch_options(recursive, options);
    let interval = options
        .interval
        .map_or(hoplix_core::DEFAULT_WATCH_INTERVAL, |seconds| {
            Duration::from_secs(u64::from(seconds))
        });
    let initial = scan_folder(&root, &watch_options).await?;
    let mut watcher = Watcher::new(watch_options.clone(), &initial);
    let name = remote
        .file_system
        .url(&remote.path)
        .unwrap_or_else(|| remote.path.clone());
    println!("{}", start_line(local, &name, interval));
    let queue = queue_for(target.max_transfers.unwrap_or(DEFAULT_PARALLELISM), options);
    let mut events = queue.subscribe();
    let driver = tokio::spawn(queue.clone().drive());
    let mut jobs: HashMap<JobId, String> = HashMap::new();
    if options.initial_sync {
        match initial_uploads(&local_endpoint, &remote, &watch_options, &queue).await {
            Ok(started) => jobs.extend(started),
            Err(error) => {
                driver.abort();
                return Err(error);
            }
        }
    }
    let (mut uploaded, mut skipped, mut failed) = (0usize, 0usize, 0usize);
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    crate::prompt::caller_handles_interrupt();
    let stop = tokio::signal::ctrl_c();
    tokio::pin!(stop);
    let result = loop {
        tokio::select! {
            _ = &mut stop => break Ok(()),
            _ = ticker.tick() => {
                let snapshot = match scan_folder(&root, &watch_options).await {
                    Ok(snapshot) => snapshot,
                    Err(error) => break Err(error),
                };
                let busy: HashSet<&str> = jobs.values().map(String::as_str).collect();
                let changes = watcher.poll(&snapshot, Instant::now(), |path| {
                    !busy.contains(&path) && hoplix_core::can_read(&root, path)
                });
                let failures = hoplix_core::apply_structure(&changes, &remote).await;
                for change in &changes {
                    let path = change.path();
                    if let Some((_, error)) = failures.iter().find(|(other, _)| other == path) {
                        failed += 1;
                        let reason = format!(": {}", describe(error.clone()));
                        eprintln!("{}", path_line("failed", path, &reason));
                        continue;
                    }
                    if let Some(line) = change_line(change) {
                        println!("{line}");
                        continue;
                    }
                    match hoplix_core::upload_request(&local_endpoint, &remote, path) {
                        Ok(request) => {
                            let id = queue.add_with(request, upload_options(path));
                            jobs.insert(id, path.to_string());
                        }
                        Err(error) => {
                            failed += 1;
                            let reason = format!(": {}", describe(error));
                            eprintln!("{}", path_line("failed", path, &reason));
                        }
                    }
                }
            }
            event = events.recv() => {
                let Some(event) = event else {
                    break Err("the transfer stopped unexpectedly".to_string());
                };
                match event {
                    TransferEvent::Updated(job) if jobs.contains_key(&job.id) => {
                        match &job.status {
                            JobStatus::Completed if job.skipped > 0 => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                skipped += 1;
                                println!("{}", path_line("skipped", &path, ""));
                            }
                            JobStatus::Completed => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                uploaded += 1;
                                let size = format!(" ({} bytes)", job.transferred);
                                println!("{}", path_line("uploaded", &path, &size));
                            }
                            JobStatus::Failed(error) => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                failed += 1;
                                let reason = format!(": {}", describe(error.clone()));
                                eprintln!("{}", path_line("failed", &path, &reason));
                            }
                            JobStatus::Cancelled => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                failed += 1;
                                eprintln!("{}", path_line("failed", &path, ": cancelled"));
                            }
                            JobStatus::Retrying(attempt) => {
                                eprintln!(
                                    "connection lost, retry {attempt} of {}",
                                    queue.retry_policy().attempts
                                );
                            }
                            _ => {}
                        }
                    }
                    TransferEvent::Verified {
                        job,
                        path,
                        verification,
                    } if jobs.contains_key(&job) => {
                        report_verification(&path, verification, false);
                    }
                    TransferEvent::Conflict(conflict) if jobs.contains_key(&conflict.job) => {
                        answer_conflict(&queue, &conflict);
                    }
                    _ => {}
                }
            }
        }
    };
    driver.abort();
    let unfinished = unfinished_uploads(jobs);
    for path in &unfinished {
        eprintln!("{}", path_line("aborted", path, ""));
    }
    println!(
        "{}",
        watch_summary(uploaded, skipped, failed, unfinished.len())
    );
    result.and_then(|()| match unfinished.len() {
        0 => Ok(()),
        count => Err(format!("stopped with {count} upload(s) unfinished")),
    })
}

// A changed file replaces its earlier upload. Where the server has the name or one of its
// folders only in another spelling, the queue asks instead and the answer skips the file.
pub(crate) fn upload_options(path: &str) -> JobOptions {
    JobOptions {
        policy: Some(ConflictPolicy::Overwrite),
        keep_modified: true,
        case_folders: path.matches('/').count(),
        ..JobOptions::default()
    }
}

// A watch runs for days, so finished jobs must leave the queue, which keeps every job until
// it is removed and walks all of them whenever a job starts or ends.
fn finish_upload(queue: &TransferQueue, jobs: &mut HashMap<JobId, String>, id: JobId) -> String {
    queue.remove(id);
    jobs.remove(&id).unwrap_or_default()
}

fn unfinished_uploads(jobs: HashMap<JobId, String>) -> Vec<String> {
    let mut paths: Vec<String> = jobs.into_values().collect();
    paths.sort();
    paths
}

fn watch_summary(uploaded: usize, skipped: usize, failed: usize, aborted: usize) -> String {
    let mut summary = format!("{uploaded} file(s) uploaded");
    if skipped > 0 {
        summary.push_str(&format!(", {skipped} skipped"));
    }
    summary.push_str(&format!(", {failed} failed"));
    if aborted > 0 {
        summary.push_str(&format!(", {aborted} aborted"));
    }
    summary
}

// Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_folders_can_be_watched() {
        let folder = std::env::temp_dir();
        assert_eq!(check_local_folder(&folder.to_string_lossy()), Ok(()));
        let missing = folder.join(format!("hoplix-cli-missing-{}", std::process::id()));
        let missing = missing.to_string_lossy().into_owned();
        assert_eq!(
            check_local_folder(&missing),
            Err(format!("{missing} is not a folder"))
        );
    }

    #[test]
    fn the_start_line_masks_the_server_folder() {
        assert_eq!(
            start_line(
                "backup",
                "sftp://demo@files.example.test/home\u{1b}[2J",
                Duration::from_secs(5)
            ),
            r"watching backup for sftp://demo@files.example.test/home\u{1b}[2J every 5 s, press Ctrl+C to stop"
        );
    }

    #[test]
    fn watched_names_are_shown_without_control_characters() {
        let name = "a\u{1b}]52;c;YQ==\u{7}b\u{202e}fdp.exe";
        let shown = r"a\u{1b}]52;c;YQ==\u{7}bfdp.exe";
        assert_eq!(
            change_line(&WatchChange::CreateDirectory(name.to_string())),
            Some(format!("created   {shown}/"))
        );
        assert_eq!(
            change_line(&WatchChange::Delete {
                path: name.to_string(),
                is_directory: false,
            }),
            Some(format!("deleted   {shown}"))
        );
        assert_eq!(
            path_line("uploaded", name, " (3 bytes)"),
            format!("uploaded  {shown} (3 bytes)")
        );
        assert_eq!(
            path_line("failed", name, ": cancelled"),
            format!("failed    {shown}: cancelled")
        );
        assert_eq!(path_line("aborted", name, ""), format!("aborted   {shown}"));
        assert_eq!(
            start_line(
                name,
                "sftp://demo@files.example.test/",
                Duration::from_secs(5)
            ),
            format!(
                "watching {shown} for sftp://demo@files.example.test/ every 5 s, press Ctrl+C to stop"
            )
        );
    }

    #[test]
    fn lists_unfinished_uploads_sorted() {
        let jobs = HashMap::from([(7, "b/second.txt".to_string()), (3, "a.txt".to_string())]);
        assert_eq!(unfinished_uploads(jobs), ["a.txt", "b/second.txt"]);
        assert!(unfinished_uploads(HashMap::new()).is_empty());
    }

    #[tokio::test]
    async fn finished_uploads_leave_the_queue() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-watch-queue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let (source, target) = (directory.join("source"), directory.join("target"));
        std::fs::create_dir_all(&source).expect("creating failed");
        std::fs::create_dir_all(&target).expect("creating failed");
        std::fs::write(source.join("a.txt"), b"a").expect("writing failed");
        let endpoint = |path: &Path| {
            SyncEndpoint::new(
                Arc::new(LocalFileSystem),
                path.to_string_lossy().into_owned(),
            )
        };
        let request = hoplix_core::upload_request(&endpoint(&source), &endpoint(&target), "a.txt")
            .expect("no request");
        let queue = TransferQueue::new(1);
        let mut events = queue.subscribe();
        let driver = tokio::spawn(queue.clone().drive());
        let id = queue.add(request);
        let mut jobs = HashMap::from([(id, "a.txt".to_string())]);
        loop {
            match events.recv().await.expect("queue stopped") {
                TransferEvent::Updated(job)
                    if job.id == id && job.status == JobStatus::Completed =>
                {
                    break;
                }
                TransferEvent::Updated(job) if job.id == id => {
                    assert!(!matches!(
                        job.status,
                        JobStatus::Failed(_) | JobStatus::Cancelled
                    ));
                }
                _ => {}
            }
        }
        assert_eq!(finish_upload(&queue, &mut jobs, id), "a.txt");
        assert!(jobs.is_empty());
        assert!(queue.snapshots().is_empty());
        driver.abort();
        assert_eq!(
            std::fs::read(target.join("a.txt")).expect("not uploaded"),
            b"a"
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    struct Upload {
        ignores_case: bool,
        warnings: Vec<Option<String>>,
        skipped: usize,
        contents: Vec<(String, String)>,
    }

    // Uploads the path into a folder that holds the existing path, as a watch does after a
    // change, and answers questions like the watch.
    async fn upload_over(path: &str, existing: &str) -> Upload {
        let directory = std::env::temp_dir().join(format!(
            "hoplix-cli-watch-{}-{}",
            existing.replace('/', "-"),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let (source, target) = (directory.join("source"), directory.join("target"));
        for (root, file, content) in [(&source, path, "new"), (&target, existing, "old")] {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().expect("no folder")).expect("creating failed");
            std::fs::write(file, content).expect("writing failed");
        }
        // The watch creates the folders of a change before it uploads the file.
        let folder = target.join(path);
        std::fs::create_dir_all(folder.parent().expect("no folder")).expect("creating failed");
        let ignores_case = target.join(existing.to_uppercase()).exists();
        let endpoint = |path: &Path| {
            SyncEndpoint::new(
                Arc::new(LocalFileSystem),
                path.to_string_lossy().into_owned(),
            )
        };
        let request = hoplix_core::upload_request(&endpoint(&source), &endpoint(&target), path)
            .expect("no request");
        let queue = TransferQueue::new(1);
        let mut events = queue.subscribe();
        let driver = tokio::spawn(queue.clone().drive());
        let id = queue.add_with(request, upload_options(path));
        let mut warnings = Vec::new();
        let skipped = loop {
            match events.recv().await.expect("queue stopped") {
                TransferEvent::Conflict(conflict) => {
                    warnings.push(crate::transfers::conflict_answer(&conflict).1);
                    answer_conflict(&queue, &conflict);
                }
                TransferEvent::Updated(job) if job.id == id && job.status.is_finished() => {
                    assert_eq!(job.status, JobStatus::Completed);
                    break job.skipped;
                }
                _ => {}
            }
        };
        driver.abort();
        let mut contents = Vec::new();
        let mut folders = vec![(target.clone(), String::new())];
        while let Some((folder, prefix)) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("listing failed") {
                let entry = entry.expect("listing failed");
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    folders.push((entry.path(), format!("{name}/")));
                } else {
                    let content = std::fs::read(entry.path()).expect("reading failed");
                    contents.push((name, String::from_utf8_lossy(&content).into_owned()));
                }
            }
        }
        contents.sort();
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
        Upload {
            ignores_case,
            warnings,
            skipped,
            contents,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn changed_files_replace_their_upload_but_never_another_spelling() {
        let same = upload_over("notes.txt", "notes.txt").await;
        assert!(same.warnings.is_empty(), "{:?}", same.warnings);
        assert_eq!(same.skipped, 0);
        assert_eq!(
            same.contents,
            [("notes.txt".to_string(), "new".to_string())]
        );

        let other = upload_over("notes.txt", "Notes.txt").await;
        if other.ignores_case {
            assert_eq!(other.warnings.len(), 1, "{:?}", other.warnings);
            let warning = other.warnings[0].as_deref().expect("no warning");
            assert!(
                warning.contains("notes.txt: the target already has Notes.txt"),
                "{warning}"
            );
            assert_eq!(other.skipped, 1);
            assert_eq!(
                other.contents,
                [("Notes.txt".to_string(), "old".to_string())]
            );
        } else {
            assert!(other.warnings.is_empty(), "{:?}", other.warnings);
            assert_eq!(other.skipped, 0);
            assert_eq!(
                other.contents,
                [
                    ("Notes.txt".to_string(), "old".to_string()),
                    ("notes.txt".to_string(), "new".to_string()),
                ]
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn changed_files_never_replace_a_file_in_a_folder_of_another_spelling() {
        let upload = upload_over("docs/notes.txt", "Docs/notes.txt").await;
        if upload.ignores_case {
            assert_eq!(upload.warnings.len(), 1, "{:?}", upload.warnings);
            let warning = upload.warnings[0].as_deref().expect("no warning");
            assert!(warning.contains("Docs"), "{warning}");
            assert_eq!(upload.skipped, 1);
            assert_eq!(
                upload.contents,
                [("Docs/notes.txt".to_string(), "old".to_string())]
            );
        } else {
            assert!(upload.warnings.is_empty(), "{:?}", upload.warnings);
            assert_eq!(upload.skipped, 0);
            assert_eq!(
                upload.contents,
                [
                    ("Docs/notes.txt".to_string(), "old".to_string()),
                    ("docs/notes.txt".to_string(), "new".to_string()),
                ]
            );
        }
    }

    #[test]
    fn summary_mentions_skipped_and_aborted_uploads_only_when_there_are_some() {
        assert_eq!(watch_summary(4, 0, 1, 0), "4 file(s) uploaded, 1 failed");
        assert_eq!(
            watch_summary(4, 0, 1, 2),
            "4 file(s) uploaded, 1 failed, 2 aborted"
        );
        assert_eq!(
            watch_summary(4, 3, 1, 2),
            "4 file(s) uploaded, 3 skipped, 1 failed, 2 aborted"
        );
    }
}
