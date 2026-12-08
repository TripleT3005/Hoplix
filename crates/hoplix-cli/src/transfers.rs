use std::collections::HashSet;
use std::io::IsTerminal;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hoplix_core::{
    ChecksumMode, Conflict, ConflictDecision, ConflictPolicy, ErrorKind, ExistingName, JobId,
    JobOptions, JobSnapshot, JobStatus, RetryPolicy, SpeedLimits, TransferEvent, TransferQueue,
    TransferRequest, Verification, can_resume, create_directory_all, is_same_file,
    is_same_or_inside, shown_name,
};

use crate::arguments::Options;
use crate::sync::{skipped_summary, warn_skipped};
use crate::{Opened, describe};

// Constants

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

// Types

struct Destination<'a> {
    directory: &'a str,
    name: Option<&'a str>,
    is_directory: bool,
}

// Transfers

pub(crate) async fn transfer(
    source: &Opened,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let entry = source
        .file_system
        .metadata(&source.path)
        .await
        .map_err(describe)?;
    if entry.is_directory() && !recursive {
        return Err(format!(
            "{} is a folder: add -r to copy it",
            shown_name(&source.path)
        ));
    }
    let (directory, name, missing) = match target.file_system.metadata(&target.path).await {
        Ok(existing) if existing.is_directory() => (target.path.clone(), None, false),
        Ok(_) if entry.is_directory() => {
            return Err(format!(
                "{} is a file, not a folder",
                shown_name(&target.path)
            ));
        }
        Ok(_) => {
            let (directory, name) = split(target);
            (directory, name, false)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let (directory, name) = split(target);
            (directory, name, true)
        }
        Err(error) => return Err(describe(error)),
    };
    let destination = Destination {
        directory: &directory,
        name: name.as_deref(),
        is_directory: entry.is_directory(),
    };
    refuse_copy_onto_itself(source, target, &destination, options).await?;
    if missing {
        create_directory_all(target.file_system.as_ref(), &directory)
            .await
            .map_err(describe)?;
    }
    if options.resume && !can_resume(source.file_system.as_ref(), target.file_system.as_ref()) {
        eprintln!(
            "this connection cannot resume: existing smaller files are copied again from the start"
        );
    }
    let queue = queue_for(1, options);
    queue.set_policy(if options.resume {
        ConflictPolicy::Resume
    } else if options.skip_existing {
        ConflictPolicy::Skip
    } else if options.keep_both {
        ConflictPolicy::Rename
    } else {
        ConflictPolicy::Overwrite
    });
    let mut events = queue.subscribe();
    let driver = tokio::spawn(queue.clone().drive());
    let verify = options.verify;
    queue.add_with(
        TransferRequest {
            source: Arc::clone(&source.file_system),
            source_path: source.path.clone(),
            target: Arc::clone(&target.file_system),
            target_directory: directory,
            target_name: name,
        },
        JobOptions {
            keep_modified: true,
            ..JobOptions::default()
        },
    );
    let interactive = std::io::stderr().is_terminal();
    let mut last_line = Instant::now() - PROGRESS_INTERVAL;
    let result = loop {
        let Some(event) = events.recv().await else {
            break Err("the transfer stopped unexpectedly".to_string());
        };
        let job = match event {
            TransferEvent::Updated(job) => job,
            TransferEvent::Verified {
                path, verification, ..
            } => {
                if verify {
                    report_verification(&path, verification, interactive);
                }
                continue;
            }
            TransferEvent::Conflict(conflict) => {
                if interactive {
                    eprint!("\r\x1b[2K");
                }
                answer_conflict(&queue, &conflict);
                continue;
            }
            _ => continue,
        };
        match &job.status {
            JobStatus::Completed => {
                if interactive {
                    eprint!("\r\x1b[2K");
                }
                println!("{}", completed_line(&job));
                break Ok(());
            }
            JobStatus::Failed(error)
                if error.kind() == ErrorKind::InvalidName && !job.rejected.is_empty() =>
            {
                if interactive {
                    eprint!("\r\x1b[2K");
                }
                for path in &job.rejected {
                    warn_skipped(path);
                }
                println!("{}", copied_to_line(&job));
                break Err(skipped_summary(job.rejected.len()));
            }
            JobStatus::Failed(error) => {
                if interactive {
                    eprintln!();
                }
                break Err(describe(error.clone()));
            }
            JobStatus::Cancelled => break Err("the transfer was cancelled".to_string()),
            JobStatus::Retrying(attempt) => {
                eprintln!(
                    "connection lost, retry {attempt} of {}",
                    queue.retry_policy().attempts
                );
            }
            JobStatus::Running if interactive && last_line.elapsed() >= PROGRESS_INTERVAL => {
                last_line = Instant::now();
                eprint!("\r\x1b[2K{}", progress_line(&job));
            }
            _ => {}
        }
    };
    driver.abort();
    result
}

// A copy onto the source would empty the file before it is read, and a folder copied into
// itself would also copy its own copy.
async fn refuse_copy_onto_itself(
    source: &Opened,
    target: &Opened,
    destination: &Destination<'_>,
    options: &Options,
) -> Result<(), String> {
    let (from, to) = (source.file_system.as_ref(), target.file_system.as_ref());
    let name = destination
        .name
        .map_or_else(|| from.file_name(&source.path).to_string(), str::to_string);
    let path = to.join(destination.directory, &name);
    if destination.is_directory {
        if is_same_or_inside(from, &source.path, to, &path).await {
            return Err(format!(
                "{} cannot be copied into itself",
                shown_name(&source.path)
            ));
        }
    } else if !options.keep_both && is_same_file(from, &source.path, to, &path).await {
        return Err(format!(
            "source and target are the same file: {}",
            shown_name(&source.path)
        ));
    }
    Ok(())
}

// Jobs

pub(crate) async fn wait_for(
    queue: &TransferQueue,
    events: &mut tokio::sync::mpsc::UnboundedReceiver<TransferEvent>,
    jobs: &[JobId],
) -> Result<(), String> {
    let interactive = std::io::stderr().is_terminal();
    let retries = queue.retry_policy().attempts;
    let all: HashSet<JobId> = jobs.iter().copied().collect();
    let mut pending = all.clone();
    let mut failures = Vec::new();
    let mut skipped = 0;
    while !pending.is_empty() {
        let Some(event) = events.recv().await else {
            return Err("the transfer stopped unexpectedly".to_string());
        };
        let job = match event {
            TransferEvent::Updated(job) => job,
            TransferEvent::Verified {
                job,
                path,
                verification,
            } if all.contains(&job) => {
                report_verification(&path, verification, interactive);
                continue;
            }
            TransferEvent::Conflict(conflict) if all.contains(&conflict.job) => {
                if interactive {
                    eprint!("\r\x1b[2K");
                }
                answer_conflict(queue, &conflict);
                continue;
            }
            _ => continue,
        };
        if !pending.contains(&job.id) {
            continue;
        }
        match &job.status {
            JobStatus::Completed => {
                pending.remove(&job.id);
                skipped += job.skipped;
            }
            JobStatus::Failed(error) => {
                pending.remove(&job.id);
                failures.push(format!(
                    "{}: {}",
                    shown_name(&job.source_path),
                    describe(error.clone())
                ));
            }
            JobStatus::Cancelled => {
                pending.remove(&job.id);
                failures.push(format!("{}: cancelled", shown_name(&job.source_path)));
            }
            JobStatus::Retrying(attempt) => {
                eprintln!("connection lost, retry {attempt} of {retries}");
            }
            _ => {}
        }
        if interactive {
            eprint!(
                "\r\x1b[2K{}/{} file(s)",
                all.len() - pending.len(),
                all.len()
            );
        }
    }
    if interactive {
        eprint!("\r\x1b[2K");
    }
    println!(
        "{}",
        copied_line(jobs.len() - failures.len() - skipped, skipped)
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} file(s) failed:\n{}",
            failures.len(),
            failures.join("\n")
        ))
    }
}

fn copied_line(copied: usize, skipped: usize) -> String {
    if skipped == 0 {
        format!("{copied} file(s) copied")
    } else {
        format!(
            "{copied} file(s) copied, {skipped} skipped because the target has the name in another spelling"
        )
    }
}

// Conflicts

// Only copies of names that differ only in case ask, also when the policy overwrites. Without a
// dialog they are skipped, unless the existing file has exactly the same name, which the
// synchronisation overwrites anyway.
pub(crate) fn conflict_answer(conflict: &Conflict) -> (ConflictDecision, Option<String>) {
    let path = shown_name(&conflict.target_path);
    let warning = match &conflict.existing_name {
        Some(ExistingName::Same) => return (ConflictDecision::Overwrite, None),
        Some(ExistingName::DiffersInCase(existing)) => format!(
            "hoplix-cli: skipped {path}: the target already has {}, which differs only in upper and lower case",
            shown_name(existing)
        ),
        Some(ExistingName::Unknown) => format!(
            "hoplix-cli: skipped {path}: it already exists, possibly under a name that differs only in upper and lower case"
        ),
        None => format!("hoplix-cli: skipped {path}: it already exists"),
    };
    (ConflictDecision::Skip, Some(warning))
}

pub(crate) fn answer_conflict(queue: &TransferQueue, conflict: &Conflict) {
    let (decision, warning) = conflict_answer(conflict);
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    queue.decide(conflict.job, decision, false);
}

pub(crate) fn queue_for(parallelism: usize, options: &Options) -> TransferQueue {
    let queue = TransferQueue::new(parallelism);
    let defaults = RetryPolicy::default();
    queue.set_retry_policy(RetryPolicy {
        attempts: options.retries.unwrap_or(defaults.attempts),
        delay: options.retry_delay.map_or(defaults.delay, |seconds| {
            Duration::from_secs(u64::from(seconds))
        }),
    });
    queue.set_speed_limits(SpeedLimits {
        download: options.limit_download,
        upload: options.limit_upload,
    });
    if options.verify {
        queue.set_checksum_mode(ChecksumMode::WhenSupported);
    }
    queue
}

fn verification_text(verification: Verification) -> String {
    match verification {
        Verification::Matched(algorithm) => format!("verified ({})", algorithm.name()),
        Verification::SizeChecked => "size checked (no checksum support)".to_string(),
        Verification::Mismatch(Some(algorithm)) => format!("MISMATCH ({})", algorithm.name()),
        Verification::Mismatch(None) => "MISMATCH (size)".to_string(),
    }
}

pub(crate) fn report_verification(path: &str, verification: Verification, interactive: bool) {
    if interactive {
        eprint!("\r\x1b[2K");
    }
    println!("{}: {}", verification_text(verification), shown_name(path));
}

fn split(target: &Opened) -> (String, Option<String>) {
    let file_system = target.file_system.as_ref();
    let name = file_system.file_name(&target.path).to_string();
    let directory = file_system
        .parent(&target.path)
        .unwrap_or_else(|| ".".to_string());
    (directory, Some(name))
}

pub(crate) fn copied_to_line(job: &JobSnapshot) -> String {
    format!(
        "{} file(s), {} bytes copied to {}",
        job.files_done - job.skipped,
        job.transferred.saturating_sub(job.existing_bytes),
        shown_name(&job.target_path)
    )
}

pub(crate) fn completed_line(job: &JobSnapshot) -> String {
    let copied = copied_to_line(job);
    if job.skipped > 0 {
        format!(
            "{copied}, {} skipped because they already exist",
            job.skipped
        )
    } else if job.existing_bytes > 0 {
        format!(
            "{copied} (resumed after {} bytes that were already there)",
            job.existing_bytes
        )
    } else {
        copied
    }
}

fn progress_line(job: &JobSnapshot) -> String {
    let percent = job.fraction() * 100.0;
    let files = match job.files_total {
        Some(total) if total > 1 => format!(" ({}/{total} files)", job.files_done),
        _ => String::new(),
    };
    let speed = job.bytes_per_second / 1024.0 / 1024.0;
    let remaining = job
        .remaining_seconds()
        .map(|seconds| format!(", {}:{:02} left", seconds / 60, seconds % 60))
        .unwrap_or_default();
    let name = shown_name(job.current_file.as_deref().unwrap_or(&job.name));
    format!("{name}: {percent:5.1} %{files}, {speed:.1} MiB/s{remaining}")
}
