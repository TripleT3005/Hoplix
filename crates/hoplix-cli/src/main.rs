mod arguments;
mod prompt;
mod target;

use std::collections::{BTreeMap, HashMap};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use hoplix_core::{
    ANONYMOUS_USER, Authentication, BoxFuture, ChecksumMode, CompareOptions, CompareStatus,
    ComparedEntry, ConflictPolicy, ConnectionOptions, ConnectionParams, DEFAULT_PARALLELISM, Entry,
    Error, ErrorKind, ExportError, ExportFile, ExportScope, FileSystem, HostKeyApprover,
    HostKeyTrust, JobId, JobOptions, JobSnapshot, JobStatus, JumpHost, Keyring, LocalFileSystem,
    PROMPT_UNAVAILABLE, Pattern, PermissionChange, ProxyCredentials, Reader, Relay, RetryPolicy,
    Route, SERVER_CLOSED, Search, SecretBackend, SharedPrompter, Side, Site, SiteExport, SiteList,
    SortKey, SortOrder, SpeedLimits, SyncAction, SyncDirection, SyncEndpoint, SyncMode,
    SyncOptions, SyncPlan, TransferEvent, TransferQueue, TransferRequest, TrustStore, Vault,
    Verification, WatchChange, WatchOptions, Watcher, Writer, can_resume, config_dir,
    create_directory_all, decrypt_export, encrypt_export, is_safe_name, jump_secret_name,
    mode_text, permission_text, proxy_secret_name, remove_recursive, secret_name,
    set_permissions_with, shown_child, sort_entries, unlock_vault, utc_date,
};
use hoplix_core::{
    AuthorizedKey, KeyInstall, generate_key, install_public_key, public_key_path, read_public_key,
};
use hoplix_core::{
    RenameRules, RenameSource, RowStatus, Timestamp, apply_step, current_names, folder_name,
    plan_renames,
};

use arguments::{Command, Invocation, Options, USAGE};
use target::{RemotePath, RemoteTarget, SiteTarget, Target};

// Constants

const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

// Types

struct Opened {
    file_system: Arc<dyn FileSystem>,
    path: String,
    max_transfers: Option<usize>,
}

// Entry point

fn main() -> ExitCode {
    let invocation = match arguments::parse(std::env::args().skip(1)) {
        Ok(invocation) => invocation,
        Err(message) => {
            eprintln!("{}", arguments::usage_error(&message));
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("hoplix-cli: {error}");
            return ExitCode::from(EXIT_FAILURE);
        }
    };
    match runtime.block_on(run(invocation)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("hoplix-cli: {message}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

// Commands

async fn run(invocation: Invocation) -> Result<(), String> {
    let options = &invocation.options;
    match invocation.command {
        Command::Help => print!("{USAGE}"),
        Command::Version => println!("hoplix-cli {}", env!("CARGO_PKG_VERSION")),
        Command::Sites => {
            let sites = load_sites()?;
            let sorted = sites.sorted();
            let width = sorted
                .iter()
                .map(|site| site.display_path().chars().count())
                .max()
                .unwrap_or(0);
            for site in sorted {
                println!("{:<width$}  {}", site.display_path(), site.address());
            }
        }
        Command::ExportSites(file) => export_sites(&file, options).await?,
        Command::KeyGen(file) => create_key(&file, options)?,
        Command::CopyId { key, target } => copy_id(&key, &target, options).await?,
        Command::ImportSites(file) => import_sites(&file, options).await?,
        Command::List(target) => {
            let opened = open(&target, options).await?;
            let mut entries = opened
                .file_system
                .list(&opened.path)
                .await
                .map_err(describe)?;
            sort_entries(&mut entries, SortKey::Name, SortOrder::Ascending);
            let file_system = opened.file_system.as_ref();
            entries.retain(|entry| {
                let safe = is_safe_name(&entry.name);
                if !safe {
                    warn_skipped(&shown_child(file_system, &opened.path, &entry.name));
                }
                safe
            });
            for entry in entries {
                let kind = match (entry.is_directory(), entry.is_link) {
                    (true, false) => "d",
                    (true, true) => "D",
                    (false, false) => "-",
                    (false, true) => "l",
                };
                let size = entry.size.map(|size| size.to_string()).unwrap_or_default();
                println!("{kind} {size:>14}  {}", entry.name);
            }
            opened.file_system.close().await;
        }
        Command::Stat(target) => {
            let opened = open(&target, options).await?;
            let properties = opened
                .file_system
                .properties(&opened.path)
                .await
                .map_err(describe)?;
            let entry = &properties.entry;
            println!("path: {}", opened.path);
            println!(
                "type: {}",
                if entry.is_directory() {
                    "directory"
                } else {
                    "file"
                }
            );
            println!("link: {}", if entry.is_link { "yes" } else { "no" });
            if let Some(size) = entry.size {
                println!("size: {size}");
            }
            if let Some(seconds) = entry
                .modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            {
                println!("modified: {} (Unix time)", seconds.as_secs());
            }
            if let Some(mode) = properties.permissions {
                println!(
                    "permissions: {} ({})",
                    mode_text(mode),
                    permission_text(mode)
                );
            }
            if let Some(owner) = &properties.owner {
                println!("owner: {owner}");
            }
            if let Some(group) = &properties.group {
                println!("group: {group}");
            }
            if let Some(attributes) = properties.attributes {
                let flag = |value: bool| if value { "yes" } else { "no" };
                println!("read-only: {}", flag(attributes.read_only));
                println!("hidden: {}", flag(attributes.hidden));
            }
            opened.file_system.close().await;
        }
        Command::Chmod {
            mode,
            target,
            recursive,
        } => {
            let opened = open(&target, options).await?;
            let change = PermissionChange {
                mode,
                recursive,
                files: true,
                folders: true,
            };
            let result =
                set_permissions_with(Arc::clone(&opened.file_system), &opened.path, change).await;
            opened.file_system.close().await;
            let changed = result.map_err(describe)?;
            if recursive {
                println!("{changed} changed");
            }
        }
        Command::Find { target, pattern } => {
            let opened = open(&target, options).await?;
            let mut search = Search::new(
                Arc::clone(&opened.file_system),
                &opened.path,
                &pattern,
                options.depth,
            );
            let mut unreadable = 0;
            while let Some(batch) = search.next_batch().await {
                if let Some(error) = batch.error {
                    unreadable += 1;
                    eprintln!("hoplix-cli: {}", describe(error));
                }
                for hit in batch.hits {
                    let marker = if hit.entry.is_directory() { "/" } else { "" };
                    println!("{}{marker}", hit.path);
                }
            }
            opened.file_system.close().await;
            if unreadable > 0 {
                return Err(format!("{unreadable} folder(s) could not be read"));
            }
        }
        Command::Rename { target, pattern } => {
            let opened = open(&target, options).await?;
            let result = rename_entries(&opened, pattern.unwrap_or_default(), options).await;
            opened.file_system.close().await;
            result?;
        }
        Command::MakeDirectory(target) => {
            let opened = open(&target, options).await?;
            opened
                .file_system
                .create_directory(&opened.path)
                .await
                .map_err(describe)?;
            opened.file_system.close().await;
        }
        Command::Remove { target, recursive } => {
            let opened = open(&target, options).await?;
            let file_system = opened.file_system.as_ref();
            let entry = file_system.metadata(&opened.path).await.map_err(describe)?;
            let result = if entry.is_directory() && !entry.is_link {
                if recursive {
                    remove_recursive(file_system, &opened.path).await
                } else {
                    file_system.remove_directory(&opened.path).await
                }
            } else {
                file_system.remove_file(&opened.path).await
            };
            result.map_err(describe)?;
            file_system.close().await;
        }
        Command::Copy {
            from,
            to,
            recursive,
        } => {
            let source = open(&from, options).await?;
            let target = open(&to, &options.for_second_target()).await?;
            let result = transfer(&source, &target, recursive, options).await;
            source.file_system.close().await;
            target.file_system.close().await;
            result?;
        }
        Command::Compare {
            left,
            right,
            recursive,
        } => {
            let left = open(&left, options).await?;
            let right = open(&right, &options.for_second_target()).await?;
            let result = compare_folders(&left, &right, recursive, options).await;
            left.file_system.close().await;
            right.file_system.close().await;
            result?;
        }
        Command::Sync {
            from,
            to,
            recursive,
        } => {
            if from == to {
                return Err("source and target are the same folder".to_string());
            }
            let source = open(&from, options).await?;
            let target = open(&to, &options.for_second_target()).await?;
            let result = synchronise(&source, &target, recursive, options).await;
            source.file_system.close().await;
            target.file_system.close().await;
            result?;
        }
        Command::Watch {
            local,
            remote,
            recursive,
        } => {
            let target = open(&remote, options).await?;
            let result = watch(&local, &target, recursive, options).await;
            target.file_system.close().await;
            result?;
        }
        Command::Move { from, to } => {
            let same = match (&from, &to) {
                (Target::Local(_), Target::Local(_)) => true,
                (Target::Remote(a), Target::Remote(b)) => a.same_server(b),
                (Target::Site(a), Target::Site(b)) => a.reference == b.reference,
                _ => false,
            };
            if !same {
                return Err("mv only works within the same server".to_string());
            }
            let opened = open(&from, options).await?;
            let destination = match &to {
                Target::Local(path) => path.clone(),
                Target::Remote(remote) => resolve(&opened, &remote.path).await?,
                Target::Site(site) => {
                    let path = site
                        .path
                        .as_ref()
                        .ok_or("mv needs a path in the destination")?;
                    resolve(&opened, path).await?
                }
            };
            opened
                .file_system
                .rename(&opened.path, &destination)
                .await
                .map_err(describe)?;
            opened.file_system.close().await;
        }
    }
    Ok(())
}

// Renaming

async fn rename_entries(opened: &Opened, pattern: String, options: &Options) -> Result<(), String> {
    let file_system = opened.file_system.as_ref();
    let mut entries = file_system.list(&opened.path).await.map_err(describe)?;
    entries.retain(|entry| is_safe_name(&entry.name));
    sort_entries(&mut entries, SortKey::Name, SortOrder::Ascending);
    let sources: Vec<RenameSource> = entries
        .iter()
        .map(|entry| RenameSource {
            name: entry.name.clone(),
            is_directory: entry.is_directory(),
            modified: entry.modified.map(Timestamp::utc),
        })
        .collect();
    let rules = RenameRules {
        pattern,
        find: options.find.clone().unwrap_or_default(),
        replace: options.replace.clone().unwrap_or_default(),
        ..RenameRules::default()
    };
    let parent = folder_name(file_system, &opened.path);
    let case_insensitive = !file_system.is_remote() && cfg!(any(windows, target_os = "macos"));
    let plan = plan_renames(&rules, &sources, &parent, &[], case_insensitive, &|name| {
        file_system.check_name(name).is_ok()
    });
    for row in plan
        .rows
        .iter()
        .filter(|row| row.status != RowStatus::Unchanged)
    {
        match rename_problem(row.status) {
            Some(problem) => println!("{} -> {} ({problem})", row.old, row.new),
            None => println!("{} -> {}", row.old, row.new),
        }
    }
    let problems = plan.rows.iter().filter(|row| row.status.is_error()).count();
    if problems > 0 {
        return Err(format!(
            "{problems} name(s) have a problem, nothing was renamed"
        ));
    }
    if options.dry_run || plan.changes() == 0 {
        println!(
            "{} of {} name(s) would change{}",
            plan.changes(),
            plan.rows.len(),
            if options.dry_run {
                ", nothing renamed (dry run)"
            } else {
                ""
            }
        );
        return Ok(());
    }
    let steps = plan.steps();
    for (index, step) in steps.iter().enumerate() {
        if let Err(error) = apply_step(file_system, &opened.path, step).await {
            let done = current_names(&plan.rows, &steps[..index]);
            let mut message = format!("renaming {} failed: {}", step.from, describe(error));
            if done.is_empty() {
                message.push_str("; nothing was renamed");
            } else {
                message.push_str("; already renamed:");
                for (old, current) in done {
                    message.push_str(&format!(
                        "
  {old} -> {current}"
                    ));
                }
            }
            return Err(message);
        }
    }
    println!("{} renamed", plan.changes());
    Ok(())
}

fn rename_problem(status: RowStatus) -> Option<&'static str> {
    match status {
        RowStatus::Unchanged | RowStatus::Ready => None,
        RowStatus::Duplicate => Some("conflict: same new name"),
        RowStatus::Exists => Some("conflict: name exists"),
        RowStatus::InvalidName => Some("invalid name"),
        RowStatus::MissingDate => Some("invalid: no date"),
    }
}

// Transfers

async fn transfer(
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
        return Err(format!("{} is a folder: add -r to copy it", source.path));
    }
    let (directory, name) = match target.file_system.metadata(&target.path).await {
        Ok(existing) if existing.is_directory() => (target.path.clone(), None),
        Ok(_) if entry.is_directory() => {
            return Err(format!("{} is a file, not a folder", target.path));
        }
        Ok(_) => split(target),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let (directory, name) = split(target);
            create_directory_all(target.file_system.as_ref(), &directory)
                .await
                .map_err(describe)?;
            (directory, name)
        }
        Err(error) => return Err(describe(error)),
    };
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
                println!(
                    "{} file(s), {} bytes copied to {}",
                    job.files_done - job.skipped,
                    job.transferred,
                    job.target_path
                );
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

async fn watch(
    local: &str,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let root = PathBuf::from(local);
    if !root.is_dir() {
        return Err(format!("{local} is not a folder"));
    }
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
                let busy: Vec<&str> = jobs.values().map(String::as_str).collect();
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
                            JobStatus::Completed => {
                                let path = jobs.remove(&job.id).unwrap_or_default();
                                uploaded += 1;
                                println!("uploaded  {path} ({} bytes)", job.transferred);
                            }
                            JobStatus::Failed(error) => {
                                let path = jobs.remove(&job.id).unwrap_or_default();
                                failed += 1;
                                eprintln!("failed    {path}: {}", describe(error.clone()));
                            }
                            JobStatus::Cancelled => {
                                let path = jobs.remove(&job.id).unwrap_or_default();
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
                    _ => {}
                }
            }
        }
    };
    driver.abort();
    println!("{uploaded} file(s) uploaded, {failed} failed");
    result
}

// Comparing

fn compare_options(recursive: bool, options: &Options) -> CompareOptions {
    CompareOptions {
        recursive,
        size_only: options.size_only,
        skip_hidden: options.skip_hidden,
        exclude: options
            .exclude
            .iter()
            .flat_map(|text| Pattern::parse_list(text))
            .collect(),
        ..CompareOptions::default()
    }
}

async fn folder(opened: &Opened) -> Result<SyncEndpoint, String> {
    let entry = opened
        .file_system
        .metadata(&opened.path)
        .await
        .map_err(describe)?;
    if !entry.is_directory() {
        return Err(format!("{} is not a folder", opened.path));
    }
    Ok(SyncEndpoint::new(
        Arc::clone(&opened.file_system),
        opened.path.clone(),
    ))
}

async fn compare_folders(
    left: &Opened,
    right: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let left = folder(left).await?;
    let right = folder(right).await?;
    let compare_options = compare_options(recursive, options).for_endpoints(&left, &right);
    for (side, endpoint) in [(Side::Left, &left), (Side::Right, &right)] {
        if compare_options.ignores_modified(side) {
            eprintln!("{}", times_note(endpoint));
        }
    }
    let entries = hoplix_core::compare(&left, &right, &compare_options)
        .await
        .map_err(describe)?;
    let differences: Vec<&ComparedEntry> = entries
        .iter()
        .filter(|entry| entry.status.is_difference())
        .collect();
    for entry in &differences {
        println!("{:<12} {}", status_word(entry.status), display_path(entry));
    }
    let equal = entries.len() - differences.len();
    println!("{} difference(s), {equal} equal", differences.len());
    Ok(())
}

fn times_note(endpoint: &SyncEndpoint) -> String {
    let name = endpoint
        .file_system
        .url(&endpoint.path)
        .unwrap_or_else(|| endpoint.path.clone());
    format!(
        "{name} cannot keep modification times; files that are newer there are compared by size"
    )
}

fn status_word(status: CompareStatus) -> &'static str {
    match status {
        CompareStatus::OnlyLeft => "only-first",
        CompareStatus::OnlyRight => "only-second",
        CompareStatus::NewerLeft => "newer-first",
        CompareStatus::NewerRight => "newer-second",
        CompareStatus::SizeDiffers => "size",
        CompareStatus::KindDiffers => "type",
        CompareStatus::InvalidName => "invalid-name",
        CompareStatus::Equal => "equal",
    }
}

fn display_path(entry: &ComparedEntry) -> String {
    if entry.is_directory() && entry.status != CompareStatus::KindDiffers {
        format!("{}/", entry.path)
    } else {
        entry.path.clone()
    }
}

// Synchronising

async fn synchronise(
    source: &Opened,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let left = folder(source).await?;
    let right = match target.file_system.metadata(&target.path).await {
        Err(error) if error.kind() == ErrorKind::NotFound && options.dry_run => {
            println!("{}", missing_folder_line(&target.path));
            SyncEndpoint::new(
                Arc::new(MissingFolder(Arc::clone(&target.file_system))),
                target.path.clone(),
            )
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            create_directory_all(target.file_system.as_ref(), &target.path)
                .await
                .map_err(describe)?;
            folder(target).await?
        }
        _ => folder(target).await?,
    };
    let sync_options = SyncOptions {
        compare: compare_options(recursive, options),
        direction: SyncDirection::LeftToRight,
        mode: if options.mirror || options.delete {
            SyncMode::Mirror
        } else {
            SyncMode::Update
        },
        delete_extra: options.delete,
    }
    .for_endpoints(&left, &right);
    if sync_options.target_ignores_modified().is_some() {
        eprintln!("{}", times_note(&right));
    }
    let plan = hoplix_core::plan(&left, &right, &sync_options)
        .await
        .map_err(describe)?;
    if options.dry_run {
        for line in plan_lines(&plan) {
            println!("{line}");
        }
    }
    println!("{}", plan_summary(&plan));
    if !options.dry_run {
        for path in &plan.rejected {
            warn_skipped(path);
        }
    }
    let rejected = || {
        if plan.rejected.is_empty() || options.dry_run {
            Ok(())
        } else {
            Err(skipped_summary(plan.rejected.len()))
        }
    };
    if options.dry_run || plan.is_empty() {
        return rejected();
    }
    let parallelism = [source.max_transfers, target.max_transfers]
        .into_iter()
        .flatten()
        .fold(DEFAULT_PARALLELISM, usize::min);
    let queue = queue_for(parallelism, options);
    let mut events = queue.subscribe();
    let driver = tokio::spawn(queue.clone().drive());
    let result = match hoplix_core::execute_plan(&plan, &left, &right, &queue).await {
        Ok(jobs) => wait_for(&mut events, &jobs, queue.retry_policy().attempts).await,
        Err(error) => Err(describe(error)),
    };
    driver.abort();
    result.and_then(|()| rejected())
}

fn warn_skipped(path: &str) {
    eprintln!("hoplix-cli: skipped, the name is not allowed here: {path}");
}

fn skipped_summary(count: usize) -> String {
    format!("{count} name(s) were skipped because they are not allowed here")
}

fn missing_folder_line(path: &str) -> String {
    format!("create    {path} (the target folder does not exist yet)")
}

#[derive(Debug)]
struct MissingFolder(Arc<dyn FileSystem>);

fn refused<T: Send + 'static>(path: &str) -> BoxFuture<'static, hoplix_core::Result<T>> {
    let error = Error::new(ErrorKind::Unsupported, format!("{path}: dry run"));
    Box::pin(async move { Err(error) })
}

impl FileSystem for MissingFolder {
    fn label(&self) -> Option<String> {
        self.0.label()
    }

    fn url(&self, path: &str) -> Option<String> {
        self.0.url(path)
    }

    fn can_read_from_offset(&self) -> bool {
        self.0.can_read_from_offset()
    }

    fn can_append(&self) -> bool {
        self.0.can_append()
    }

    fn can_set_modified(&self) -> bool {
        self.0.can_set_modified()
    }

    fn can_set_permissions(&self) -> bool {
        self.0.can_set_permissions()
    }

    fn check_name(&self, name: &str) -> hoplix_core::Result<()> {
        self.0.check_name(name)
    }

    fn child(&self, base: &str, name: &str) -> hoplix_core::Result<String> {
        self.0.child(base, name)
    }

    fn file_name<'a>(&self, path: &'a str) -> &'a str {
        self.0.file_name(path)
    }

    fn home(&self) -> BoxFuture<'_, hoplix_core::Result<String>> {
        refused("~")
    }

    fn list(&self, _path: &str) -> BoxFuture<'_, hoplix_core::Result<Vec<Entry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Entry>> {
        let error = Error::new(ErrorKind::NotFound, path);
        Box::pin(async move { Err(error) })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn rename(&self, from: &str, _to: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(from)
    }

    fn open_read(&self, path: &str, _offset: u64) -> BoxFuture<'_, hoplix_core::Result<Reader>> {
        refused(path)
    }

    fn open_write(&self, path: &str, _offset: u64) -> BoxFuture<'_, hoplix_core::Result<Writer>> {
        refused(path)
    }

    fn join(&self, base: &str, name: &str) -> String {
        self.0.join(base, name)
    }

    fn parent(&self, path: &str) -> Option<String> {
        self.0.parent(path)
    }
}

fn plan_lines(plan: &SyncPlan) -> Vec<String> {
    let mut lines: Vec<String> = plan
        .actions
        .iter()
        .map(|action| match action {
            SyncAction::CreateDirectory { path, .. } => format!("create    {path}/"),
            SyncAction::Copy { path, size, .. } => format!("copy      {path} ({size} bytes)"),
            SyncAction::Delete {
                path, is_directory, ..
            } => format!("delete    {path}{}", if *is_directory { "/" } else { "" }),
        })
        .collect();
    lines.extend(
        plan.conflicts
            .iter()
            .map(|path| format!("skip      {path} (file and folder with the same name)")),
    );
    lines.extend(
        plan.rejected
            .iter()
            .map(|path| format!("skip      {path} (name not allowed here)")),
    );
    lines
}

fn plan_summary(plan: &SyncPlan) -> String {
    let summary = plan.summary();
    let mut text = format!(
        "{} file(s) to copy ({} bytes), {} folder(s) to create, {} to delete",
        summary.to_right, summary.bytes_to_right, summary.directories, summary.deletions
    );
    if summary.conflicts > 0 {
        text.push_str(&format!(", {} skipped", summary.conflicts));
    }
    if summary.rejected > 0 {
        text.push_str(&format!(
            ", {} skipped because the name is not allowed here",
            summary.rejected
        ));
    }
    text
}

async fn wait_for(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<TransferEvent>,
    jobs: &[JobId],
    retries: u32,
) -> Result<(), String> {
    let interactive = std::io::stderr().is_terminal();
    let mut finished: Vec<JobId> = Vec::new();
    let mut failures = Vec::new();
    while finished.len() < jobs.len() {
        let Some(event) = events.recv().await else {
            return Err("the transfer stopped unexpectedly".to_string());
        };
        let job = match event {
            TransferEvent::Updated(job) => job,
            TransferEvent::Verified {
                job,
                path,
                verification,
            } if jobs.contains(&job) => {
                report_verification(&path, verification, interactive);
                continue;
            }
            _ => continue,
        };
        if !jobs.contains(&job.id) || finished.contains(&job.id) {
            continue;
        }
        match &job.status {
            JobStatus::Completed => finished.push(job.id),
            JobStatus::Failed(error) => {
                finished.push(job.id);
                failures.push(format!("{}: {}", job.source_path, describe(error.clone())));
            }
            JobStatus::Cancelled => {
                finished.push(job.id);
                failures.push(format!("{}: cancelled", job.source_path));
            }
            JobStatus::Retrying(attempt) => {
                eprintln!("connection lost, retry {attempt} of {retries}");
            }
            _ => {}
        }
        if interactive {
            eprint!("\r\x1b[2K{}/{} file(s)", finished.len(), jobs.len());
        }
    }
    if interactive {
        eprint!("\r\x1b[2K");
    }
    println!("{} file(s) copied", jobs.len() - failures.len());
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

fn queue_for(parallelism: usize, options: &Options) -> TransferQueue {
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

fn report_verification(path: &str, verification: Verification, interactive: bool) {
    if interactive {
        eprint!("\r\x1b[2K");
    }
    println!("{}: {path}", verification_text(verification));
}

fn split(target: &Opened) -> (String, Option<String>) {
    let file_system = target.file_system.as_ref();
    let name = file_system.file_name(&target.path).to_string();
    let directory = file_system
        .parent(&target.path)
        .unwrap_or_else(|| ".".to_string());
    (directory, Some(name))
}

fn completed_line(job: &JobSnapshot) -> String {
    let copied = job.files_done - job.skipped;
    let bytes = job.transferred.saturating_sub(job.existing_bytes);
    if job.skipped > 0 {
        format!(
            "{copied} file(s), {bytes} bytes copied to {}, {} skipped because they already exist",
            job.target_path, job.skipped
        )
    } else if job.existing_bytes > 0 {
        format!(
            "{copied} file(s), {bytes} bytes copied to {} (resumed after {} bytes that were already there)",
            job.target_path, job.existing_bytes
        )
    } else {
        format!(
            "{copied} file(s), {bytes} bytes copied to {}",
            job.target_path
        )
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
    let name = job.current_file.as_deref().unwrap_or(&job.name);
    format!("{name}: {percent:5.1} %{files}, {speed:.1} MiB/s{remaining}")
}

// Connecting

async fn open(target: &Target, options: &Options) -> Result<Opened, String> {
    match target {
        Target::Local(path) => Ok(Opened {
            file_system: Arc::new(LocalFileSystem),
            path: path.clone(),
            max_transfers: None,
        }),
        Target::Remote(remote) if remote.protocol.is_s3() => {
            let (params, connection) = s3_connection(remote, options)?;
            let route = route(options)?;
            let file_system = connect(&params, &route, &connection, options).await?;
            let path = locate(file_system.as_ref(), &remote.path).await?;
            Ok(Opened {
                file_system,
                path,
                max_transfers: None,
            })
        }
        Target::Remote(remote) => {
            let params = ConnectionParams {
                protocol: remote.protocol,
                host: remote.host.clone(),
                port: remote.port,
                username: remote.username.clone(),
                authentication: authentication(remote, options)?,
            };
            let route = route(options)?;
            let file_system =
                connect(&params, &route, &ConnectionOptions::default(), options).await?;
            let path = locate(file_system.as_ref(), &remote.path).await?;
            Ok(Opened {
                file_system,
                path,
                max_transfers: None,
            })
        }
        Target::Site(target) => {
            let sites = load_sites()?;
            let site = find_site(&sites, target)?;
            let (params, route) = site_connection(site, options).await?;
            let mut connection = site.options.clone();
            if site.protocol.is_s3() {
                connection.s3.session_token = options
                    .session_token_env
                    .as_deref()
                    .map(|name| secret(name, "session token"))
                    .transpose()?;
            }
            let file_system = connect(&params, &route, &connection, options).await?;
            let path = target
                .path
                .clone()
                .unwrap_or_else(|| RemotePath::from_site(&site.remote_path));
            let path = locate(file_system.as_ref(), &path).await?;
            Ok(Opened {
                file_system,
                path,
                max_transfers: site.max_transfers,
            })
        }
    }
}

fn s3_connection(
    remote: &RemoteTarget,
    options: &Options,
) -> Result<(ConnectionParams, ConnectionOptions), String> {
    let access_key = options
        .access_key
        .clone()
        .ok_or("s3:// targets need --access-key <id> and --secret-env <name>")?;
    let variable = options
        .secret_env
        .as_deref()
        .ok_or("s3:// targets need --access-key <id> and --secret-env <name>")?;
    let mut settings = hoplix_core::S3Options {
        bucket: remote.host.clone(),
        region: options.region.clone().unwrap_or_default(),
        path_style: options.path_style,
        plain_http: options
            .endpoint
            .as_ref()
            .is_some_and(|endpoint| endpoint.plain_http),
        session_token: options
            .session_token_env
            .as_deref()
            .map(|name| secret(name, "session token"))
            .transpose()?,
    };
    let (host, port) = match &options.endpoint {
        Some(endpoint) => (
            endpoint.host.clone(),
            endpoint.port.unwrap_or_else(|| settings.default_port()),
        ),
        None => (settings.default_endpoint(), settings.default_port()),
    };
    if settings.plain_http {
        eprintln!(
            "Warning: {host} is reached over unencrypted HTTP; use it only for local test servers"
        );
    }
    settings.region = settings.region.trim().to_string();
    let params = ConnectionParams {
        protocol: hoplix_core::Protocol::S3,
        host,
        port,
        username: access_key,
        authentication: Authentication::Password(secret(variable, "secret access key")?),
    };
    let connection = ConnectionOptions {
        s3: settings,
        ..ConnectionOptions::default()
    };
    Ok((params, connection))
}

async fn locate(file_system: &dyn FileSystem, path: &RemotePath) -> Result<String, String> {
    match path {
        RemotePath::Absolute(path) => Ok(path.clone()),
        RemotePath::Home(relative) => {
            let home = file_system.home().await.map_err(describe)?;
            Ok(if relative.is_empty() {
                home
            } else {
                file_system.join(&home, relative)
            })
        }
    }
}

async fn resolve(opened: &Opened, path: &RemotePath) -> Result<String, String> {
    locate(opened.file_system.as_ref(), path).await
}

async fn connect(
    params: &ConnectionParams,
    route: &Route,
    connection: &ConnectionOptions,
    options: &Options,
) -> Result<Arc<dyn FileSystem>, String> {
    let mut trust_store = TrustStore::default_location().ok_or("no folder for the trust files")?;
    if let Some(path) = &options.known_hosts {
        trust_store.known_hosts.clone_from(path);
    }
    if let Some(path) = &options.trusted_certificates {
        trust_store.certificates.clone_from(path);
    }
    let hops = route.jump_hosts.len() + 1;
    let prompter =
        prompt::is_available().then(|| Arc::new(prompt::TerminalPrompter) as SharedPrompter);
    let trusted: Arc<Mutex<Vec<HostKeyTrust>>> = Arc::default();
    let approver = host_key_approver(Arc::clone(&trusted), hops, &params.host, options);
    loop {
        let known = trusted.lock().map(|list| list.clone()).unwrap_or_default();
        let error = match hoplix_core::connect_via_approving(
            params,
            route,
            connection,
            &trust_store,
            &known,
            prompter.clone(),
            Some(Arc::clone(&approver)),
        )
        .await
        {
            Ok(file_system) => return Ok(file_system),
            Err(error) => error,
        };
        if let Some(message) = refused_anonymous(params, &error) {
            return Err(message);
        }
        let mut list = trusted.lock().map_err(|error| error.to_string())?;
        let (trust, notice) = next_trust(error, &list, hops, &params.host, options)?;
        eprintln!("{notice}");
        list.push(trust);
    }
}

fn host_key_approver(
    trusted: Arc<Mutex<Vec<HostKeyTrust>>>,
    hops: usize,
    target: &str,
    options: &Options,
) -> HostKeyApprover {
    let target = target.to_string();
    let options = options.clone();
    Arc::new(move |error: &Error| {
        let mut list = trusted.lock().ok()?;
        let (trust, notice) = next_trust(error.clone(), &list, hops, &target, &options).ok()?;
        eprintln!("{notice}");
        list.push(trust.clone());
        Some(trust)
    })
}

fn refused_anonymous(params: &ConnectionParams, error: &Error) -> Option<String> {
    let label = params.label();
    let refused = params.is_anonymous()
        && error.kind() == ErrorKind::AuthenticationFailed
        && error.hop().is_none()
        && error.detail() == label;
    refused.then(|| {
        let target = label
            .strip_prefix(&format!("{ANONYMOUS_USER}@"))
            .unwrap_or(&label);
        format!(
            "the server {target} refused the anonymous sign-in; it probably does not allow it. Sign in with a user name and password, for example {} with --password-env <name>",
            params.url("/").replacen("://", "://<user>@", 1)
        )
    })
}

fn next_trust(
    error: Error,
    trusted: &[HostKeyTrust],
    hops: usize,
    target: &str,
    options: &Options,
) -> Result<(HostKeyTrust, String), String> {
    let trust = HostKeyTrust::for_error(&error, options.remember_host_key)
        .filter(|_| trusted.len() < hops && !trusted.iter().any(|trust| trust.answers(&error)));
    let Some(trust) = trust else {
        return Err(describe(error));
    };
    let what = if error.kind() == ErrorKind::UnknownHostKey {
        "server key"
    } else {
        "certificate"
    };
    let host = error.hop().unwrap_or(target);
    let fingerprint = &trust.fingerprint;
    if !options.accept_host_key && !options.remember_host_key {
        return Err(format!(
            "the {what} of {host} is not trusted ({fingerprint}). Check it and run again with --accept-host-key or --remember-host-key"
        ));
    }
    let notice = format!("Trusting {what} {fingerprint} of {host}");
    Ok((trust, notice))
}

fn route(options: &Options) -> Result<Route, String> {
    let proxy = match &options.proxy {
        Some(proxy) => {
            let mut proxy = proxy.clone();
            if let (Some(username), Some(variable)) =
                (&options.proxy_user, &options.proxy_password_env)
            {
                proxy.credentials = Some(ProxyCredentials {
                    username: username.clone(),
                    password: secret(variable, "proxy password")?,
                });
            }
            Some(proxy)
        }
        None => None,
    };
    let mut route = Route {
        proxy,
        ..Route::default()
    };
    if let Some(jump) = &options.jump {
        let authentication = jump_authentication(options)?;
        if options.jump_relay {
            route.relay = Some(Relay {
                host: jump.host.clone(),
                port: jump.port,
                username: jump.username.clone(),
                authentication,
            });
        } else {
            route.jump_hosts.push(JumpHost {
                host: jump.host.clone(),
                port: jump.port,
                username: jump.username.clone(),
                authentication,
            });
        }
    }
    Ok(route)
}

fn jump_authentication(options: &Options) -> Result<Authentication, String> {
    if let Some(key) = &options.jump_key {
        let passphrase = options
            .jump_passphrase_env
            .as_deref()
            .map(|name| secret(name, "passphrase of the jump host key"))
            .transpose()?;
        return Ok(Authentication::KeyFile {
            path: key.clone(),
            passphrase,
        });
    }
    match &options.jump_password_env {
        Some(name) => Ok(Authentication::Password(secret(
            name,
            "password of the jump host",
        )?)),
        None => Ok(Authentication::Agent),
    }
}

fn authentication(remote: &RemoteTarget, options: &Options) -> Result<Authentication, String> {
    if options.agent {
        if !remote.protocol.supports_key_files() {
            return Err("--agent only works with SFTP and SCP".to_string());
        }
        return Ok(Authentication::Agent);
    }
    if let Some(key) = &options.key {
        let passphrase = options
            .passphrase_env
            .as_deref()
            .map(|name| secret(name, "key passphrase"))
            .transpose()?;
        return Ok(Authentication::KeyFile {
            path: PathBuf::from(key),
            passphrase,
        });
    }
    match options.password_env.as_deref() {
        Some(name) => Ok(Authentication::Password(secret(
            name,
            &format!("password of {}", remote.host),
        )?)),
        None if remote.username == ANONYMOUS_USER && !remote.protocol.supports_key_files() => {
            Ok(Authentication::anonymous())
        }
        None if remote.protocol.uses_ssh() && prompt::is_available() => {
            Ok(Authentication::Password(String::new()))
        }
        None => Err(
            "sign in needs --key <file>, --agent or --password-env <name> (or a terminal that answers the server's prompts)"
                .to_string(),
        ),
    }
}

// SSH keys

fn create_key(file: &Path, options: &Options) -> Result<(), String> {
    let passphrase = options
        .passphrase_env
        .as_deref()
        .map(|name| secret(name, "key passphrase"))
        .transpose()?;
    let comment = options.comment.clone().unwrap_or_else(default_comment);
    let created = generate_key(file, &comment, passphrase.as_deref(), options.overwrite).map_err(
        |error| {
            if error.kind() == ErrorKind::AlreadyExists {
                format!(
                    "{} already exists, pass --overwrite to replace it",
                    error.detail()
                )
            } else {
                describe(error)
            }
        },
    )?;
    println!("private key file: {}", created.private_path.display());
    println!("public key file:  {}", created.public_path.display());
    println!("fingerprint:      {}", created.fingerprint);
    println!("{}", created.public_line);
    Ok(())
}

fn default_comment() -> String {
    let variable = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    };
    let user = variable(&["USER", "USERNAME"]);
    let host = variable(&["HOSTNAME", "COMPUTERNAME"]);
    match (user, host) {
        (Some(user), Some(host)) => format!("{user}@{}", host.to_lowercase()),
        (Some(user), None) => user,
        _ => String::new(),
    }
}

fn authorized_entry(file: &Path) -> Result<AuthorizedKey, String> {
    match read_public_key(file) {
        Ok(entry) => Ok(entry),
        Err(error) => {
            let public = public_key_path(file);
            if public.is_file() {
                read_public_key(&public).map_err(describe)
            } else {
                Err(describe(error))
            }
        }
    }
}

async fn copy_id(file: &Path, target: &Target, options: &Options) -> Result<(), String> {
    let entry = authorized_entry(file)?;
    let opened = open(target, options).await?;
    let label = opened.file_system.label().unwrap_or_default();
    let result = install_public_key(opened.file_system.as_ref(), &entry).await;
    opened.file_system.close().await;
    match result.map_err(describe)? {
        KeyInstall::Added => println!(
            "added {} to ~/.ssh/authorized_keys on {label}",
            entry.fingerprint
        ),
        KeyInstall::AlreadyPresent => println!(
            "{} is already in ~/.ssh/authorized_keys on {label}, nothing changed",
            entry.fingerprint
        ),
    }
    Ok(())
}

// Sites

fn load_sites() -> Result<SiteList, String> {
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    SiteList::load(&directory).map_err(|error| format!("the sites could not be read: {error}"))
}

fn find_site<'a>(sites: &'a SiteList, target: &SiteTarget) -> Result<&'a Site, String> {
    sites.find(&target.reference).map_err(|matches| {
        if matches.is_empty() {
            format!(
                "no saved site is called {} (see hoplix-cli sites)",
                target.reference
            )
        } else {
            let names: Vec<String> = matches.iter().map(|site| site.display_path()).collect();
            format!(
                "several sites are called {}: {}. Use group/name (with %2F) instead",
                target.reference,
                names.join(", ")
            )
        }
    })
}

async fn site_connection(
    site: &Site,
    options: &Options,
) -> Result<(ConnectionParams, Route), String> {
    let own_route = options.jump.is_some() || options.proxy.is_some();
    let password_env = options.sign_in_variable(site.protocol.is_s3());
    let own_sign_in = options.agent || options.key.is_some() || password_env.is_some();
    let mut wanted = Vec::new();
    if !own_sign_in {
        wanted.push(secret_name(&site.id));
    }
    if !own_route {
        wanted.push(jump_secret_name(&site.id, 0));
        wanted.push(proxy_secret_name(&site.id));
    }
    let names: Vec<String> = site
        .saved_secret_names()
        .into_iter()
        .filter(|name| wanted.contains(name))
        .collect();
    let mut saved = saved_secrets(&names, options).await?;
    let route = if own_route {
        route(options)?
    } else {
        site.route(
            saved.remove(&jump_secret_name(&site.id, 0)),
            saved.remove(&proxy_secret_name(&site.id)),
        )
    };
    let mut params = site.to_params(None);
    if options.agent {
        params.authentication = Authentication::Agent;
        return Ok((params, route));
    }
    if let Some(key) = &options.key {
        let passphrase = options
            .passphrase_env
            .as_deref()
            .map(|name| secret(name, "key passphrase"))
            .transpose()?;
        params.authentication = Authentication::KeyFile {
            path: PathBuf::from(key),
            passphrase,
        };
        return Ok((params, route));
    }
    if let Some(access_key) = options
        .access_key
        .as_ref()
        .filter(|_| site.protocol.is_s3())
    {
        params.username.clone_from(access_key);
    }
    if let Some(name) = password_env {
        params.authentication = Authentication::Password(secret(
            name,
            &format!("password of {}", site.display_path()),
        )?);
        return Ok((params, route));
    }
    let saved = saved.remove(&secret_name(&site.id));
    if saved.is_none() && !site.uses_key_file() && !site.uses_agent() && !site.is_anonymous() {
        return Err(format!(
            "no password is saved for the site {}: pass --password-env <name>",
            site.name
        ));
    }
    let mut params = site.to_params(saved);
    if let Some(access_key) = options
        .access_key
        .as_ref()
        .filter(|_| site.protocol.is_s3())
    {
        params.username.clone_from(access_key);
    }
    Ok((params, route))
}

async fn saved_secrets(
    names: &[String],
    options: &Options,
) -> Result<BTreeMap<String, String>, String> {
    let mut secrets = BTreeMap::new();
    if names.is_empty() {
        return Ok(secrets);
    }
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    let vault = match SecretBackend::detect(&directory) {
        SecretBackend::Vault => Some(open_vault(&directory, options).await?),
        SecretBackend::Keyring => None,
    };
    let keyring = Keyring::default();
    for name in names {
        let value = match &vault {
            Some(vault) => vault.get(name).map_err(describe)?,
            None => keyring.get(name).await.map_err(describe)?,
        };
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            secrets.insert(name.clone(), value);
        }
    }
    Ok(secrets)
}

// Site lists

async fn export_sites(file: &Path, options: &Options) -> Result<(), String> {
    let sites = load_sites()?;
    let scope = match &options.folder {
        Some(folder) => {
            let folder = hoplix_core::normalize_folder(folder);
            if !sites.all_folders().contains(&folder) {
                return Err(format!("there is no site group called {folder}"));
            }
            ExportScope::Folder(folder)
        }
        None => ExportScope::All,
    };
    let list = SiteExport::select(&sites, &scope);
    let mut export = SiteExport {
        list,
        secrets: BTreeMap::new(),
    };
    let text = if options.include_passwords {
        let password = options
            .password_env
            .as_deref()
            .map(|name| secret(name, "export password"))
            .transpose()?
            .unwrap_or_default();
        export.secrets = read_secrets(&export.list, options).await?;
        encrypt_export(export.clone(), password)
            .await
            .map_err(describe_export)?
    } else {
        export.to_plain_text()
    };
    std::fs::write(file, text).map_err(|error| format!("{}: {error}", file.display()))?;
    println!(
        "{} site(s) exported to {}",
        export.site_count(),
        file.display()
    );
    Ok(())
}

async fn import_sites(file: &Path, options: &Options) -> Result<(), String> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let export = match ExportFile::parse(&text).map_err(describe_export)? {
        ExportFile::Plain(export) => export,
        ExportFile::Encrypted(sealed) => {
            let variable = options.password_env.as_deref().ok_or(
                "the site list is encrypted: pass its password with --password-env <name>",
            )?;
            decrypt_export(sealed, secret(variable, "export password")?)
                .await
                .map_err(describe_export)?
        }
    };
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    let mut sites = load_sites()?;
    let folder = options
        .folder
        .clone()
        .unwrap_or_else(|| format!("Imported {}", utc_date(std::time::SystemTime::now())));
    let summary = export.import_into(&mut sites, &folder);
    let mut vault = None;
    if !summary.stored.is_empty() && SecretBackend::detect(&directory) == SecretBackend::Vault {
        vault = Some(open_vault(&directory, options).await?);
    }
    sites
        .save(&directory)
        .map_err(|error| format!("the sites could not be saved: {error}"))?;
    for (name, value) in &summary.stored {
        match &mut vault {
            Some(vault) => vault.set(name, value).map_err(describe)?,
            None => Keyring::default()
                .set(name, value)
                .await
                .map_err(describe)?,
        }
    }
    let place = if summary.folder.is_empty() {
        "the top level".to_string()
    } else {
        format!("the folder {}", summary.folder)
    };
    println!("{} site(s) imported into {place}", summary.sites);
    Ok(())
}

async fn read_secrets(
    list: &SiteList,
    options: &Options,
) -> Result<BTreeMap<String, String>, String> {
    let names: Vec<String> = list
        .sites
        .iter()
        .flat_map(Site::saved_secret_names)
        .collect();
    saved_secrets(&names, options).await
}

async fn open_vault(directory: &Path, options: &Options) -> Result<Vault, String> {
    let variable = options
        .master_password_env
        .as_deref()
        .ok_or_else(|| describe(Error::new(ErrorKind::VaultLocked, "")))?;
    unlock_vault(
        directory.to_path_buf(),
        secret(variable, "master password")?,
    )
    .await
    .map_err(describe)
}

fn describe_export(error: ExportError) -> String {
    match error {
        ExportError::NotASiteList => "the file is not a Hoplix site list".to_string(),
        ExportError::NewerVersion => {
            "the site list was made by a newer Hoplix version; update Hoplix first".to_string()
        }
        ExportError::WrongPassword => "the password of the site list is wrong".to_string(),
        ExportError::Damaged => "the site list is damaged or was changed".to_string(),
        ExportError::EmptyPassword => "the export password must not be empty".to_string(),
        ExportError::Encryption => "the site list could not be encrypted".to_string(),
    }
}

fn secret(name: &str, purpose: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| {
        format!(
            "the environment variable for the {purpose} is not set (options ending in -env take its name, not the value)"
        )
    })
}

// Errors

fn describe(error: hoplix_core::Error) -> String {
    let text = describe_kind(&error);
    match error.hop() {
        Some(hop) if !text.contains(hop) => format!("{text} (at {hop})"),
        _ => text,
    }
}

fn describe_kind(error: &hoplix_core::Error) -> String {
    let detail = error.detail();
    match error.kind() {
        ErrorKind::NotFound => format!("not found: {detail}"),
        ErrorKind::PermissionDenied => format!("permission denied: {detail}"),
        ErrorKind::NotADirectory => format!("not a folder: {detail}"),
        ErrorKind::AlreadyExists => format!("already exists: {detail}"),
        ErrorKind::DirectoryNotEmpty => format!("folder is not empty (use rm -r): {detail}"),
        ErrorKind::ConnectionFailed => match detail.split_once(&format!(": {SERVER_CLOSED}: ")) {
            Some((target, message)) => format!("{target} closed the connection: {message}"),
            None => format!("connection failed: {detail}"),
        },
        ErrorKind::AuthenticationFailed => match detail.strip_suffix(PROMPT_UNAVAILABLE) {
            Some(host) => format!(
                "sign-in failed for {host}the server asks for input such as a one-time code, but stdin is not a terminal. Run hoplix-cli in a terminal to answer"
            ),
            None => format!("sign-in failed for {detail}"),
        },
        ErrorKind::InvalidKey => format!("the key file could not be read: {detail}"),
        ErrorKind::UnknownHostKey => format!("unknown server key: {detail}"),
        ErrorKind::UntrustedCertificate => format!("untrusted certificate: {detail}"),
        ErrorKind::CertificateChanged => format!(
            "WARNING: the server certificate has changed ({detail}) and is not signed by a trusted authority. Someone could be intercepting the connection. Remove the old entry from the trusted certificates file if the change is expected"
        ),
        ErrorKind::HostKeyChanged => format!(
            "WARNING: the server key has changed ({detail}). Someone could be intercepting the connection. Remove the old entry from the known hosts file if the change is expected"
        ),
        ErrorKind::WrongMasterPassword => "the master password is wrong".to_string(),
        ErrorKind::VaultLocked => {
            "the saved passwords are locked: pass --master-password-env <name>".to_string()
        }
        ErrorKind::SecretStorage => format!("the system keyring failed: {detail}"),
        ErrorKind::ChecksumMismatch => {
            format!("the checksum of the copy does not match the original: {detail}")
        }
        ErrorKind::InsufficientStorage => format!(
            "the server refused the file: it is too large or there is not enough space: {detail}"
        ),
        ErrorKind::InvalidName => format!("skipped, the name is not allowed here: {detail}"),
        ErrorKind::Unsupported => format!("not supported here: {detail}"),
        ErrorKind::Other => detail.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoplix_core::{BoxFuture, Entry, HostAddress, Reader, Writer};

    // Secrets

    #[test]
    fn missing_variables_are_described_without_their_name() {
        let error = secret("HOPLIX_MISSING_MARKER", "proxy password").expect_err("set");
        assert!(error.contains("proxy password"));
        assert!(!error.contains("MARKER"));
    }

    // Server roots

    #[derive(Debug)]
    struct Mapped {
        base: PathBuf,
    }

    impl Mapped {
        fn local(&self, path: &str) -> String {
            self.base
                .join(path.trim_start_matches('/'))
                .to_string_lossy()
                .into_owned()
        }
    }

    impl FileSystem for Mapped {
        fn label(&self) -> Option<String> {
            Some("demo@files.example.test:2222".to_string())
        }

        fn home(&self) -> BoxFuture<'_, hoplix_core::Result<String>> {
            Box::pin(async { Ok("/".to_string()) })
        }

        fn list(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Vec<Entry>>> {
            LocalFileSystem.list(&self.local(path))
        }

        fn metadata(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Entry>> {
            LocalFileSystem.metadata(&self.local(path))
        }

        fn create_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
            LocalFileSystem.create_directory(&self.local(path))
        }

        fn remove_file(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
            LocalFileSystem.remove_file(&self.local(path))
        }

        fn remove_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
            LocalFileSystem.remove_directory(&self.local(path))
        }

        fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
            LocalFileSystem.rename(&self.local(from), &self.local(to))
        }

        fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, hoplix_core::Result<Reader>> {
            LocalFileSystem.open_read(&self.local(path), offset)
        }

        fn open_write(
            &self,
            path: &str,
            offset: u64,
        ) -> BoxFuture<'_, hoplix_core::Result<Writer>> {
            LocalFileSystem.open_write(&self.local(path), offset)
        }

        fn join(&self, base: &str, name: &str) -> String {
            format!("{}/{name}", base.trim_end_matches('/'))
        }

        fn parent(&self, path: &str) -> Option<String> {
            let trimmed = path.trim_end_matches('/');
            match trimmed.rfind('/') {
                _ if trimmed.is_empty() => None,
                Some(0) => Some("/".to_string()),
                Some(index) => Some(trimmed[..index].to_string()),
                None => None,
            }
        }
    }

    fn server_root(name: &str) -> (PathBuf, Opened) {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let server = directory.join("server");
        std::fs::create_dir_all(server.join("docs")).expect("creating failed");
        std::fs::write(server.join("top.txt"), b"top").expect("writing failed");
        std::fs::write(server.join("docs").join("a.txt"), b"a").expect("writing failed");
        let opened = Opened {
            file_system: Arc::new(Mapped { base: server }),
            path: "/".to_string(),
            max_transfers: None,
        };
        (directory, opened)
    }

    fn local_target(path: &Path) -> Opened {
        Opened {
            file_system: Arc::new(LocalFileSystem),
            path: path.to_string_lossy().into_owned(),
            max_transfers: None,
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("no runtime")
            .block_on(future)
    }

    #[test]
    fn refused_anonymous_sign_ins_ask_for_a_user_name() {
        let params = |text: &str| {
            let Ok(Target::Remote(remote)) = Target::parse(text) else {
                panic!("{text} is not a server address");
            };
            ConnectionParams {
                protocol: remote.protocol,
                host: remote.host.clone(),
                port: remote.port,
                username: remote.username.clone(),
                authentication: authentication(&remote, &Options::default()).expect("no sign-in"),
            }
        };
        let anonymous = params("ftp://127.0.0.1:2221/");
        let refused = Error::new(ErrorKind::AuthenticationFailed, anonymous.label());
        let message = refused_anonymous(&anonymous, &refused).expect("no anonymous hint");
        assert!(message.starts_with(
            "the server 127.0.0.1:2221 refused the anonymous sign-in; it probably does not allow it."
        ));
        assert!(message.contains("ftp://<user>@127.0.0.1:2221/ with --password-env <name>"));
        assert!(!message.contains("Check"));

        let proxy = Error::new(
            ErrorKind::AuthenticationFailed,
            "the proxy rejected the user name or password",
        );
        assert_eq!(refused_anonymous(&anonymous, &proxy), None);
        let jump = refused.clone().at_hop("jump.example.test");
        assert_eq!(refused_anonymous(&anonymous, &jump), None);
        let offline = Error::new(ErrorKind::ConnectionFailed, anonymous.label());
        assert_eq!(refused_anonymous(&anonymous, &offline), None);

        let named = ConnectionParams {
            username: "demo".to_string(),
            ..anonymous
        };
        let failed = Error::new(ErrorKind::AuthenticationFailed, named.label());
        assert_eq!(refused_anonymous(&named, &failed), None);
        assert_eq!(describe(failed), "sign-in failed for demo@127.0.0.1:2221");
    }
    #[test]
    fn copying_a_server_root_uses_the_host_name() {
        let (directory, source) = server_root("root-copy");
        let target = directory.join("target");
        std::fs::create_dir_all(&target).expect("creating failed");
        let result = block_on(transfer(
            &source,
            &local_target(&target),
            true,
            &Options::default(),
        ));
        assert_eq!(result, Ok(()));
        let copied = target.join("files.example.test_2222");
        assert_eq!(
            std::fs::read(copied.join("top.txt")).expect("top.txt missing"),
            b"top"
        );
        assert!(copied.join("docs").join("a.txt").is_file());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn synchronising_from_a_server_root_needs_no_name() {
        let (directory, source) = server_root("root-sync");
        let target = directory.join("mirror");
        let result = block_on(synchronise(
            &source,
            &local_target(&target),
            true,
            &Options::default(),
        ));
        assert_eq!(result, Ok(()));
        assert_eq!(
            std::fs::read(target.join("top.txt")).expect("top.txt missing"),
            b"top"
        );
        assert!(target.join("docs").join("a.txt").is_file());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn synchronising_creates_every_missing_level_of_the_target() {
        let (directory, source) = server_root("nested-sync");
        let local = directory
            .join("local")
            .join("does")
            .join("not")
            .join("exist");
        assert_eq!(
            block_on(synchronise(
                &source,
                &local_target(&local),
                true,
                &Options::default()
            )),
            Ok(())
        );
        assert!(local.join("docs").join("a.txt").is_file());

        let (server_directory, server) = server_root("nested-sync-server");
        let remote = Opened {
            path: "/x/a/b".to_string(),
            ..server
        };
        let back = directory.join("back");
        std::fs::create_dir_all(&back).expect("creating failed");
        std::fs::write(back.join("b.txt"), b"b").expect("writing failed");
        assert_eq!(
            block_on(synchronise(
                &local_target(&back),
                &remote,
                true,
                &Options::default()
            )),
            Ok(())
        );
        assert!(server_directory.join("server/x/a/b/b.txt").is_file());
        std::fs::remove_dir_all(server_directory).expect("cleaning up failed");
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn copies_into_missing_parent_folders_create_them() {
        let (directory, source) = server_root("nested-copy");
        let folder_target = directory.join("one").join("two").join("copy");
        assert_eq!(
            block_on(transfer(
                &source,
                &local_target(&folder_target),
                true,
                &Options::default()
            )),
            Ok(())
        );
        assert!(folder_target.join("docs").join("a.txt").is_file());

        let file_source = Opened {
            path: "/top.txt".to_string(),
            ..source
        };
        let file_target = directory.join("three").join("four").join("top.txt");
        assert_eq!(
            block_on(transfer(
                &file_source,
                &local_target(&file_target),
                false,
                &Options::default()
            )),
            Ok(())
        );
        assert_eq!(std::fs::read(&file_target).expect("missing"), b"top");

        let blocked = directory.join("blocker");
        std::fs::write(&blocked, b"x").expect("writing failed");
        let result = block_on(transfer(
            &file_source,
            &local_target(&blocked.join("sub").join("top.txt")),
            false,
            &Options::default(),
        ));
        assert!(result.is_err());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_missing_target_keeps_the_abilities_of_its_file_system() {
        let local = SyncEndpoint::new(Arc::new(LocalFileSystem), "source");
        let missing = SyncEndpoint::new(
            Arc::new(MissingFolder(Arc::new(LocalFileSystem))),
            "missing",
        );
        let options = SyncOptions {
            compare: CompareOptions::default(),
            direction: SyncDirection::LeftToRight,
            mode: SyncMode::Update,
            delete_extra: false,
        }
        .for_endpoints(&local, &missing);
        assert_eq!(options.target_ignores_modified(), None);
        assert!(missing.file_system.can_set_modified());
        assert_eq!(
            missing.file_system.check_name("a:b").is_ok(),
            LocalFileSystem.check_name("a:b").is_ok()
        );

        let remote = MissingFolder(Arc::new(Mapped {
            base: PathBuf::from("unused"),
        }));
        assert_eq!(
            remote.label().as_deref(),
            Some("demo@files.example.test:2222")
        );
        assert!(remote.is_remote());
    }

    // Host key trust

    const JUMP: &str = "bastion.example.test";
    const TARGET: &str = "127.0.0.1";
    const SHARED: &str = "SHA256:shared";

    fn unknown(host: &str, hop: Option<&str>) -> Error {
        let error = Error::new(ErrorKind::UnknownHostKey, SHARED).at_address(host, 22);
        match hop {
            Some(label) => error.at_hop(label),
            None => error,
        }
    }

    fn accepting(remember: bool) -> Options {
        Options {
            accept_host_key: !remember,
            remember_host_key: remember,
            ..Options::default()
        }
    }

    #[test]
    fn every_hop_is_trusted_on_its_own_even_with_the_same_key() {
        let options = accepting(false);
        let jump_label = format!("hop@{JUMP}");
        let (jump, notice) =
            next_trust(unknown(JUMP, Some(&jump_label)), &[], 2, TARGET, &options).expect("jump");
        assert_eq!(jump.address, HostAddress::new(JUMP, 22));
        assert!(!jump.remember);
        assert_eq!(
            notice,
            format!("Trusting server key {SHARED} of {jump_label}")
        );

        let trusted = vec![jump];
        let (target, notice) =
            next_trust(unknown(TARGET, None), &trusted, 2, TARGET, &options).expect("target");
        assert_eq!(target.address, HostAddress::new(TARGET, 22));
        assert_eq!(notice, format!("Trusting server key {SHARED} of {TARGET}"));

        let error = next_trust(
            unknown(JUMP, Some(&jump_label)),
            &trusted,
            2,
            TARGET,
            &options,
        )
        .expect_err("trusted twice");
        assert_eq!(
            error,
            format!("unknown server key: {SHARED} (at {jump_label})")
        );
        let trusted = vec![trusted[0].clone(), target];
        assert!(next_trust(unknown("third.test", None), &trusted, 2, TARGET, &options).is_err());
    }

    #[test]
    fn keys_are_only_approved_with_the_option_and_once_per_hop() {
        let refused = host_key_approver(Arc::default(), 1, TARGET, &Options::default());
        assert_eq!(refused(&unknown(TARGET, None)), None);

        let trusted = Arc::default();
        let approver = host_key_approver(Arc::clone(&trusted), 2, TARGET, &accepting(true));
        let jump = approver(&unknown(JUMP, Some("hop"))).expect("jump");
        assert_eq!(jump.address, HostAddress::new(JUMP, 22));
        assert!(jump.remember);
        assert_eq!(approver(&unknown(JUMP, Some("hop"))), None);
        let changed = Error::new(ErrorKind::HostKeyChanged, SHARED).at_address(TARGET, 22);
        assert_eq!(approver(&changed), None);
        assert!(approver(&unknown(TARGET, None)).is_some());
        assert_eq!(approver(&unknown("third.test", None)), None);
        assert_eq!(trusted.lock().expect("poisoned").len(), 2);
    }

    // Transfers

    fn finished(transferred: u64, existing_bytes: u64, skipped: usize) -> JobSnapshot {
        JobSnapshot {
            id: 1,
            name: "demo.iso".to_string(),
            source_path: "/srv/demo.iso".to_string(),
            target_path: "demo.iso".to_string(),
            is_directory: false,
            status: hoplix_core::JobStatus::Completed,
            transferred,
            existing_bytes,
            total: Some(transferred),
            files_done: 1,
            files_total: Some(1),
            skipped,
            rejected: Vec::new(),
            bytes_per_second: 0.0,
            current_file: None,
            checksum: None,
            elapsed: Duration::ZERO,
        }
    }

    #[test]
    fn resumed_copies_report_only_the_transferred_bytes() {
        assert_eq!(
            completed_line(&finished(1000, 0, 0)),
            "1 file(s), 1000 bytes copied to demo.iso"
        );
        assert_eq!(
            completed_line(&finished(1000, 400, 0)),
            "1 file(s), 600 bytes copied to demo.iso (resumed after 400 bytes that were already there)"
        );
        assert_eq!(
            completed_line(&finished(1000, 1000, 1)),
            "0 file(s), 0 bytes copied to demo.iso, 1 skipped because they already exist"
        );
    }

    // Renaming

    #[test]
    fn renaming_previews_applies_and_refuses_conflicts() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        for name in ["a.txt", "b.txt", "notes.md"] {
            std::fs::write(directory.join(name), name).expect("writing failed");
        }
        let names = || {
            let mut names: Vec<String> = std::fs::read_dir(&directory)
                .expect("reading failed")
                .map(|entry| {
                    entry
                        .expect("entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            names.sort();
            names
        };
        let opened = local_target(&directory);
        let options = |find: &str, dry_run: bool| Options {
            find: Some(find.to_string()),
            replace: Some("x".to_string()),
            dry_run,
            ..Options::default()
        };
        block_on(rename_entries(
            &opened,
            String::new(),
            &options(".txt", true),
        ))
        .expect("dry run failed");
        assert_eq!(names(), ["a.txt", "b.txt", "notes.md"]);
        let error = block_on(rename_entries(
            &opened,
            "same".to_string(),
            &Options::default(),
        ))
        .expect_err("duplicates were renamed");
        assert!(error.contains("3 name(s) have a problem"), "{error}");
        block_on(rename_entries(
            &opened,
            "[C]-[N][E]".to_string(),
            &options(".txt", false),
        ))
        .expect("renaming failed");
        assert_eq!(names(), ["1-ax", "2-bx", "3-notes.md"]);
        std::fs::remove_dir_all(&directory).expect("cleaning up failed");
    }

    // Synchronising

    #[test]
    fn a_dry_run_into_a_missing_folder_plans_everything_and_creates_nothing() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-dry-run-{}", std::process::id()));
        let source = directory.join("source");
        std::fs::create_dir_all(source.join("docs")).expect("creating failed");
        std::fs::write(source.join("docs").join("a.txt"), b"demo").expect("writing failed");
        let target = directory.join("missing");
        let opened = |path: &Path| Opened {
            file_system: Arc::new(LocalFileSystem),
            path: path.to_string_lossy().into_owned(),
            max_transfers: None,
        };
        let options = Options {
            dry_run: true,
            ..Options::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let missing = SyncEndpoint::new(
                Arc::new(MissingFolder(Arc::new(LocalFileSystem))),
                target.to_string_lossy().into_owned(),
            );
            let left = folder(&opened(&source)).await.expect("source");
            let plan = hoplix_core::plan(
                &left,
                &missing,
                &SyncOptions {
                    compare: compare_options(true, &options),
                    direction: SyncDirection::LeftToRight,
                    mode: SyncMode::Update,
                    delete_extra: false,
                },
            )
            .await
            .expect("plan");
            assert_eq!(
                plan_lines(&plan),
                ["create    docs/", "copy      docs/a.txt (4 bytes)"]
            );
            assert_eq!(
                synchronise(&opened(&source), &opened(&target), true, &options).await,
                Ok(())
            );
        });
        assert!(!target.exists());
        assert!(missing_folder_line("backup").contains("does not exist yet"));
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn remembering_is_asked_for_and_untrusted_keys_are_refused() {
        let (trust, _) =
            next_trust(unknown(TARGET, None), &[], 1, TARGET, &accepting(true)).expect("trust");
        assert!(trust.remember);

        let error = next_trust(unknown(TARGET, None), &[], 1, TARGET, &Options::default())
            .expect_err("trusted without asking");
        assert!(error.starts_with(&format!(
            "the server key of {TARGET} is not trusted ({SHARED})"
        )));

        let certificate =
            Error::new(ErrorKind::UntrustedCertificate, SHARED).at_address(TARGET, 990);
        let (trust, notice) =
            next_trust(certificate, &[], 1, TARGET, &accepting(false)).expect("certificate");
        assert_eq!(trust.address, HostAddress::new(TARGET, 990));
        assert_eq!(notice, format!("Trusting certificate {SHARED} of {TARGET}"));

        let failed = Error::new(ErrorKind::ConnectionFailed, TARGET).at_address(TARGET, 22);
        assert_eq!(
            next_trust(failed, &[], 1, TARGET, &accepting(false)),
            Err(format!("connection failed: {TARGET}"))
        );
    }

    // SSH keys

    #[test]
    fn keygen_writes_both_files_and_keeps_existing_ones() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-keygen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let file = directory.join("hoplix_demo_ed25519");
        let options = Options {
            comment: Some("demo@files".to_string()),
            ..Options::default()
        };
        create_key(&file, &options).expect("creating failed");
        assert!(file.is_file() && public_key_path(&file).is_file());
        let first = std::fs::read_to_string(public_key_path(&file)).expect("reading failed");
        assert!(first.starts_with("ssh-ed25519 ") && first.ends_with(" demo@files\n"));

        let error = create_key(&file, &options).expect_err("an existing key was replaced");
        assert!(error.contains("--overwrite"), "{error}");
        assert_eq!(
            std::fs::read_to_string(public_key_path(&file)).expect("reading failed"),
            first
        );
        let replacing = Options {
            overwrite: true,
            ..options
        };
        create_key(&file, &replacing).expect("replacing failed");
        let entry = authorized_entry(&file).expect("the public key was not found");
        assert_ne!(format!("{}\n", entry.line), first);
        assert!(entry.fingerprint.starts_with("SHA256:"));
        assert!(authorized_entry(&directory.join("missing.pub")).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
