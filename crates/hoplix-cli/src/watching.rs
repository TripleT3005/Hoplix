use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hoplix_core::{
    ConflictPolicy, DEFAULT_PARALLELISM, JobId, JobOptions, JobStatus, LocalFileSystem, Pattern,
    SyncAction, SyncDirection, SyncEndpoint, SyncMode, SyncOptions, TransferEvent, TransferQueue,
    WatchChange, WatchOptions, Watcher,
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
    let shown = root.display().to_string();
    tokio::task::spawn_blocking(move || hoplix_core::scan(&root, &options))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{shown}: {error}"))
}

fn change_line(change: &WatchChange) -> Option<String> {
    match change {
        WatchChange::CreateDirectory(path) => Some(format!("created   {path}/")),
        WatchChange::Delete { path, is_directory } => Some(format!(
            "deleted   {path}{}",
            if *is_directory { "/" } else { "" }
        )),
        WatchChange::Upload { .. } => None,
    }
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
        Err(format!("{local} is not a folder"))
    }
}

pub(crate) async fn watch(
    local: &str,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    check_local_folder(local)?;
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
    println!(
        "watching {local} for {name} every {} s, press Ctrl+C to stop",
        interval.as_secs()
    );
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
    let (mut uploaded, mut failed) = (0usize, 0usize);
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
                        eprintln!("failed    {path}: {}", describe(error.clone()));
                        continue;
                    }
                    if let Some(line) = change_line(change) {
                        println!("{line}");
                        continue;
                    }
                    match hoplix_core::upload_request(&local_endpoint, &remote, path) {
                        Ok(request) => {
                            let id = queue.add_with(
                                request,
                                JobOptions {
                                    policy: Some(ConflictPolicy::Overwrite),
                                    keep_modified: true,
                                    ..JobOptions::default()
                                },
                            );
                            jobs.insert(id, path.to_string());
                        }
                        Err(error) => {
                            failed += 1;
                            eprintln!("failed    {path}: {}", describe(error));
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
                                println!("skipped   {path}");
                            }
                            JobStatus::Completed => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                uploaded += 1;
                                println!("uploaded  {path} ({} bytes)", job.transferred);
                            }
                            JobStatus::Failed(error) => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                failed += 1;
                                eprintln!("failed    {path}: {}", describe(error.clone()));
                            }
                            JobStatus::Cancelled => {
                                let path = finish_upload(&queue, &mut jobs, job.id);
                                failed += 1;
                                eprintln!("failed    {path}: cancelled");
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
        eprintln!("aborted   {path}");
    }
    println!("{}", watch_summary(uploaded, failed, unfinished.len()));
    result.and_then(|()| match unfinished.len() {
        0 => Ok(()),
        count => Err(format!("stopped with {count} upload(s) unfinished")),
    })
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

fn watch_summary(uploaded: usize, failed: usize, aborted: usize) -> String {
    let summary = format!("{uploaded} file(s) uploaded, {failed} failed");
    if aborted == 0 {
        summary
    } else {
        format!("{summary}, {aborted} aborted")
    }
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

    #[test]
    fn summary_mentions_aborted_uploads_only_when_there_are_some() {
        assert_eq!(watch_summary(4, 1, 0), "4 file(s) uploaded, 1 failed");
        assert_eq!(
            watch_summary(4, 1, 2),
            "4 file(s) uploaded, 1 failed, 2 aborted"
        );
    }
}
