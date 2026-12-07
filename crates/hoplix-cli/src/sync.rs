use std::sync::Arc;

use hoplix_core::{
    BoxFuture, CompareOptions, CompareStatus, ComparedEntry, DEFAULT_PARALLELISM, Entry, Error,
    ErrorKind, FileSystem, Pattern, Reader, Side, SyncAction, SyncDirection, SyncEndpoint,
    SyncMode, SyncOptions, SyncPlan, Writer, create_directory_all, shown_name,
};

use crate::arguments::Options;
use crate::transfers::{queue_for, wait_for};
use crate::{Opened, describe};

// Comparing

pub(crate) fn compare_options(recursive: bool, options: &Options) -> CompareOptions {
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

pub(crate) async fn folder(opened: &Opened) -> Result<SyncEndpoint, String> {
    let entry = opened
        .file_system
        .metadata(&opened.path)
        .await
        .map_err(describe)?;
    if !entry.is_directory() {
        return Err(format!("{} is not a folder", shown_name(&opened.path)));
    }
    Ok(SyncEndpoint::new(
        Arc::clone(&opened.file_system),
        opened.path.clone(),
    ))
}

pub(crate) async fn compare_folders(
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
    let unreadable = differences
        .iter()
        .filter(|entry| entry.status == CompareStatus::Unreadable)
        .count();
    match unreadable {
        0 => Ok(()),
        count => Err(unreadable_summary(count)),
    }
}

pub(crate) fn times_note(endpoint: &SyncEndpoint) -> String {
    let name = endpoint
        .file_system
        .url(&endpoint.path)
        .unwrap_or_else(|| endpoint.path.clone());
    format!(
        "{} cannot keep modification times; files that are newer there are compared by size",
        shown_name(&name)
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
        CompareStatus::Unreadable => "unreadable",
        CompareStatus::Equal => "equal",
    }
}

fn display_path(entry: &ComparedEntry) -> String {
    if entry.is_directory() && entry.status != CompareStatus::KindDiffers {
        format!("{}/", shown_name(&entry.path))
    } else {
        shown_name(&entry.path).into_owned()
    }
}

// Synchronising

pub(crate) async fn synchronise(
    source: &Opened,
    target: &Opened,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let left = folder(source).await?;
    // Checked before a missing target is created, which planning would only refuse afterwards.
    let planned = SyncEndpoint::new(Arc::clone(&target.file_system), target.path.clone());
    hoplix_core::check_separate_folders(&left, &planned).map_err(describe)?;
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
    if !sync_options.targets_ignoring_modified().is_empty() {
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
        for path in &plan.unreadable {
            warn_unreadable(path);
        }
    }
    let rejected = || {
        if options.dry_run {
            Ok(())
        } else if !plan.rejected.is_empty() {
            Err(skipped_summary(plan.rejected.len()))
        } else if !plan.unreadable.is_empty() {
            Err(unreadable_summary(plan.unreadable.len()))
        } else {
            Ok(())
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
        Ok(jobs) => wait_for(&queue, &mut events, &jobs).await,
        Err(error) => Err(describe(error)),
    };
    driver.abort();
    result.and_then(|()| rejected())
}

pub(crate) fn warn_skipped(path: &str) {
    let path = shown_name(path);
    eprintln!("hoplix-cli: skipped, the name is not allowed here: {path}");
}

pub(crate) fn warn_unreadable(path: &str) {
    let path = shown_name(path);
    eprintln!("hoplix-cli: skipped, the folder cannot be read: {path}");
}

pub(crate) fn unreadable_summary(count: usize) -> String {
    format!("{count} folder(s) were skipped because they cannot be read")
}

pub(crate) fn skipped_summary(count: usize) -> String {
    format!("{count} name(s) were skipped because they are not allowed here")
}

pub(crate) fn missing_folder_line(path: &str) -> String {
    let path = shown_name(path);
    format!("create    {path} (the target folder does not exist yet)")
}

#[derive(Debug)]
pub(crate) struct MissingFolder(pub(crate) Arc<dyn FileSystem>);

pub(crate) fn refused<T: Send + 'static>(path: &str) -> BoxFuture<'static, hoplix_core::Result<T>> {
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

pub(crate) fn plan_lines(plan: &SyncPlan) -> Vec<String> {
    let mut lines: Vec<String> = plan
        .actions
        .iter()
        .map(|action| match action {
            SyncAction::CreateDirectory { path, .. } => {
                format!("create    {}/", shown_name(path))
            }
            SyncAction::Copy { path, size, .. } => {
                format!("copy      {} ({size} bytes)", shown_name(path))
            }
            SyncAction::Delete {
                path, is_directory, ..
            } => format!(
                "delete    {}{}",
                shown_name(path),
                if *is_directory { "/" } else { "" }
            ),
        })
        .collect();
    lines.extend(plan.conflicts.iter().map(|path| {
        format!(
            "skip      {} (file and folder with the same name)",
            shown_name(path)
        )
    }));
    lines.extend(
        plan.rejected
            .iter()
            .map(|path| format!("skip      {} (name not allowed here)", shown_name(path))),
    );
    lines.extend(
        plan.unreadable
            .iter()
            .map(|path| format!("skip      {}/ (folder cannot be read)", shown_name(path))),
    );
    lines
}

pub(crate) fn plan_summary(plan: &SyncPlan) -> String {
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
    if summary.unreadable > 0 {
        text.push_str(&format!(
            ", {} folder(s) skipped because they cannot be read",
            summary.unreadable
        ));
    }
    text
}
