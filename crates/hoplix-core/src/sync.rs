use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use percent_encoding::percent_decode_str;

use crate::{
    CaseCheck, ConflictPolicy, Entry, Error, ErrorKind, FileSystem, JobId, JobOptions, Result,
    SiteLimit, TransferQueue, TransferRequest, compare_names, is_safe_name, wildcard,
};

// Constants

pub const DEFAULT_TIME_TOLERANCE: Duration = Duration::from_secs(2);
const MAX_DEPTH: usize = 64;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompareStatus {
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    SizeDiffers,
    KindDiffers,
    InvalidName,
    Unreadable,
    Equal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    text: String,
    folded: Vec<char>,
    folder: Option<Vec<char>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareOptions {
    pub recursive: bool,
    pub size_only: bool,
    pub time_tolerance: Duration,
    pub skip_hidden: bool,
    pub exclude: Vec<Pattern>,
    pub left_keeps_modified: bool,
    pub right_keeps_modified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparedEntry {
    pub path: String,
    pub name: String,
    pub left: Option<Entry>,
    pub right: Option<Entry>,
    pub status: CompareStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncDirection {
    #[default]
    LeftToRight,
    RightToLeft,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncMode {
    #[default]
    Update,
    Mirror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncOptions {
    pub compare: CompareOptions,
    pub direction: SyncDirection,
    pub mode: SyncMode,
    pub delete_extra: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncAction {
    CreateDirectory {
        side: Side,
        path: String,
    },
    Copy {
        from: Side,
        path: String,
        size: u64,
        modified: Option<SystemTime>,
        case_clash: bool,
    },
    Delete {
        side: Side,
        path: String,
        is_directory: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncPlan {
    pub actions: Vec<SyncAction>,
    pub conflicts: Vec<String>,
    pub rejected: Vec<String>,
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncSummary {
    pub to_right: usize,
    pub to_left: usize,
    pub bytes_to_right: u64,
    pub bytes_to_left: u64,
    pub directories: usize,
    pub deletions: usize,
    pub conflicts: usize,
    pub rejected: usize,
    pub unreadable: usize,
}

#[derive(Debug, Clone)]
pub struct SyncEndpoint {
    pub file_system: Arc<dyn FileSystem>,
    pub path: String,
}

// Statuses

impl CompareStatus {
    pub fn is_difference(self) -> bool {
        self != Self::Equal
    }

    #[must_use]
    pub fn mirrored(self) -> Self {
        match self {
            Self::OnlyLeft => Self::OnlyRight,
            Self::OnlyRight => Self::OnlyLeft,
            Self::NewerLeft => Self::NewerRight,
            Self::NewerRight => Self::NewerLeft,
            other => other,
        }
    }
}

impl Side {
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

impl ComparedEntry {
    pub fn is_directory(&self) -> bool {
        self.left
            .as_ref()
            .or(self.right.as_ref())
            .is_some_and(Entry::is_directory)
    }

    pub fn depth(&self) -> usize {
        self.path.matches('/').count()
    }

    fn source(&self, side: Side) -> Option<&Entry> {
        match side {
            Side::Left => self.left.as_ref(),
            Side::Right => self.right.as_ref(),
        }
    }
}

// Patterns

impl Pattern {
    pub fn new(text: &str) -> Self {
        let text = text.trim().to_string();
        let folded: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
        let folder = text.ends_with('/').then(|| {
            let mut folder = folded.clone();
            while folder.last() == Some(&'/') {
                folder.pop();
            }
            folder
        });
        Self {
            text,
            folded,
            folder,
        }
    }

    pub fn parse_list(text: &str) -> Vec<Self> {
        text.split([';', ',', '\n'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(Self::new)
            .collect()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn matches(&self, candidate: &str) -> bool {
        let candidate: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
        wildcard::matches(&self.folded, &candidate, true)
    }

    pub fn excludes(&self, name: &str, path: &str) -> bool {
        let fold =
            |text: &str| -> Vec<char> { text.chars().flat_map(char::to_lowercase).collect() };
        let (pattern, scoped) = match &self.folder {
            Some(folder) => (folder.as_slice(), folder.contains(&'/')),
            None => (self.folded.as_slice(), self.text.contains('/')),
        };
        wildcard::matches(pattern, &fold(name), true)
            || (scoped && wildcard::matches(pattern, &fold(path), true))
    }
}

// Options

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            recursive: false,
            size_only: false,
            time_tolerance: DEFAULT_TIME_TOLERANCE,
            skip_hidden: false,
            exclude: Vec::new(),
            left_keeps_modified: true,
            right_keeps_modified: true,
        }
    }
}

impl CompareOptions {
    #[must_use]
    pub fn with_modified_support(mut self, left: bool, right: bool) -> Self {
        self.left_keeps_modified &= left;
        self.right_keeps_modified &= right;
        self
    }

    #[must_use]
    pub fn for_endpoints(self, left: &SyncEndpoint, right: &SyncEndpoint) -> Self {
        self.with_modified_support(
            left.file_system.can_set_modified(),
            right.file_system.can_set_modified(),
        )
    }

    pub fn ignores_modified(&self, side: Side) -> bool {
        !self.size_only
            && match side {
                Side::Left => !self.left_keeps_modified,
                Side::Right => !self.right_keeps_modified,
            }
    }

    pub fn includes(&self, name: &str, path: &str) -> bool {
        if self.skip_hidden && name.starts_with('.') {
            return false;
        }
        !self
            .exclude
            .iter()
            .any(|pattern| pattern.excludes(name, path))
    }

    fn status(&self, left: Option<&Entry>, right: Option<&Entry>) -> CompareStatus {
        if left
            .or(right)
            .is_some_and(|entry| !is_safe_name(&entry.name))
        {
            return CompareStatus::InvalidName;
        }
        let (left, right) = match (left, right) {
            (Some(left), Some(right)) => (left, right),
            (Some(_), None) => return CompareStatus::OnlyLeft,
            (None, _) => return CompareStatus::OnlyRight,
        };
        if left.is_directory() != right.is_directory() {
            return CompareStatus::KindDiffers;
        }
        if left.is_directory() {
            return CompareStatus::Equal;
        }
        if !self.size_only
            && let (Some(a), Some(b)) = (left.modified, right.modified)
        {
            let (a, b) = coarsen(a, b);
            let same_size = left.size.is_some() && left.size == right.size;
            if newer(a, b, self.time_tolerance) && (self.left_keeps_modified || !same_size) {
                return CompareStatus::NewerLeft;
            }
            if newer(b, a, self.time_tolerance) && (self.right_keeps_modified || !same_size) {
                return CompareStatus::NewerRight;
            }
        }
        match (left.size, right.size) {
            (Some(a), Some(b)) if a != b => CompareStatus::SizeDiffers,
            _ => CompareStatus::Equal,
        }
    }
}

fn coarsen(a: SystemTime, b: SystemTime) -> (SystemTime, SystemTime) {
    let unit = precision(a).max(precision(b));
    (truncate(a, unit), truncate(b, unit))
}

fn precision(time: SystemTime) -> u64 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(elapsed) if elapsed.subsec_nanos() == 0 && elapsed.as_secs() % 86_400 == 0 => 86_400,
        Ok(elapsed) if elapsed.subsec_nanos() == 0 && elapsed.as_secs() % 60 == 0 => 60,
        _ => 1,
    }
}

fn truncate(time: SystemTime, unit: u64) -> SystemTime {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(time, |elapsed| {
            SystemTime::UNIX_EPOCH + Duration::from_secs(elapsed.as_secs() / unit * unit)
        })
}

fn newer(a: SystemTime, b: SystemTime, tolerance: Duration) -> bool {
    a.duration_since(b)
        .is_ok_and(|difference| difference > tolerance)
}

// Comparing

pub fn compare_entries(
    prefix: &str,
    left: &[Entry],
    right: &[Entry],
    options: &CompareOptions,
) -> Vec<ComparedEntry> {
    let path_of = |name: &str| {
        if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        }
    };
    let (left, right) = (by_name(left), by_name(right));
    let mut names: Vec<&str> = left
        .keys()
        .chain(right.keys().filter(|name| !left.contains_key(*name)))
        .copied()
        .filter(|name| options.includes(name, &path_of(name)))
        .collect();
    names.sort_unstable();
    let mut result: Vec<ComparedEntry> = names
        .into_iter()
        .map(|name| {
            let left = left.get(name).copied().cloned();
            let right = right.get(name).copied().cloned();
            let status = options.status(left.as_ref(), right.as_ref());
            ComparedEntry {
                path: path_of(name),
                name: name.to_string(),
                left,
                right,
                status,
            }
        })
        .collect();
    result.sort_by(|a, b| {
        b.is_directory()
            .cmp(&a.is_directory())
            .then_with(|| compare_names(&a.name, &b.name))
    });
    result
}

fn by_name(entries: &[Entry]) -> HashMap<&str, &Entry> {
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        map.entry(entry.name.as_str()).or_insert(entry);
    }
    map
}

pub async fn compare(
    left: &SyncEndpoint,
    right: &SyncEndpoint,
    options: &CompareOptions,
) -> Result<Vec<ComparedEntry>> {
    let mut result = Vec::new();
    let mut unreadable = HashSet::new();
    let mut pending = VecDeque::from([(
        String::new(),
        Some(left.path.clone()),
        Some(right.path.clone()),
        0,
    )]);
    while let Some((prefix, left_path, right_path, depth)) = pending.pop_front() {
        let listed = async {
            let left_entries = match &left_path {
                Some(path) => left.file_system.list(path).await?,
                None => Vec::new(),
            };
            let right_entries = match &right_path {
                Some(path) => right.file_system.list(path).await?,
                None => Vec::new(),
            };
            Ok::<_, crate::Error>((left_entries, right_entries))
        }
        .await;
        // A subfolder that cannot be listed is reported instead of ending the whole comparison;
        // nothing below it is copied or deleted.
        let (left_entries, right_entries) = match listed {
            Ok(entries) => entries,
            Err(error) if depth > 0 && error.kind() == ErrorKind::PermissionDenied => {
                unreadable.insert(prefix);
                continue;
            }
            Err(error) => return Err(error),
        };
        let mut entries = compare_entries(&prefix, &left_entries, &right_entries, options);
        for entry in &mut entries {
            let allowed = left.file_system.check_name(&entry.name).is_ok()
                && right.file_system.check_name(&entry.name).is_ok();
            if !allowed {
                entry.status = CompareStatus::InvalidName;
            }
        }
        if options.recursive && depth < MAX_DEPTH {
            for entry in &entries {
                if matches!(
                    entry.status,
                    CompareStatus::KindDiffers | CompareStatus::InvalidName
                ) || !entry.is_directory()
                {
                    continue;
                }
                let walkable = [&entry.left, &entry.right]
                    .into_iter()
                    .flatten()
                    .all(|side| side.is_directory() && !side.is_link);
                if !walkable {
                    continue;
                }
                let child =
                    |side: &Option<Entry>, base: &Option<String>, endpoint: &SyncEndpoint| {
                        side.as_ref()
                            .and(base.as_ref())
                            .and_then(|base| endpoint.file_system.child(base, &entry.name).ok())
                    };
                pending.push_back((
                    entry.path.clone(),
                    child(&entry.left, &left_path, left),
                    child(&entry.right, &right_path, right),
                    depth + 1,
                ));
            }
        }
        result.extend(entries);
    }
    for entry in &mut result {
        if unreadable.contains(&entry.path) {
            entry.status = CompareStatus::Unreadable;
        }
    }
    result.sort_by(|a, b| compare_paths(&a.path, &b.path));
    Ok(result)
}

pub fn refine(entries: &[ComparedEntry], options: &CompareOptions) -> Vec<ComparedEntry> {
    entries
        .iter()
        .filter(|entry| options.recursive || !entry.path.contains('/'))
        .filter(|entry| {
            let mut prefix = String::new();
            entry.path.split('/').all(|part| {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                options.includes(part, &prefix)
            })
        })
        .map(|entry| ComparedEntry {
            status: if matches!(
                entry.status,
                CompareStatus::InvalidName | CompareStatus::Unreadable
            ) {
                entry.status
            } else {
                options.status(entry.left.as_ref(), entry.right.as_ref())
            },
            ..entry.clone()
        })
        .collect()
}

fn compare_paths(a: &str, b: &str) -> Ordering {
    let mut left = a.split('/');
    let mut right = b.split('/');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ordering = compare_names(x, y);
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

// Planning

pub fn build_plan(entries: &[ComparedEntry], options: &SyncOptions) -> SyncPlan {
    let mut deletions = Vec::new();
    let mut directories = Vec::new();
    let mut copies = Vec::new();
    let mut conflicts = Vec::new();
    let mut rejected = Vec::new();
    let mut unreadable = Vec::new();
    let clashes = case_clashes(entries);
    for entry in entries {
        if entry.is_directory() && !options.compare.recursive {
            continue;
        }
        if entry.status == CompareStatus::InvalidName {
            if is_relevant(entry, options) {
                rejected.push(entry.path.clone());
            }
            continue;
        }
        if entry.status == CompareStatus::Unreadable {
            unreadable.push(entry.path.clone());
            continue;
        }
        let decision = match options.direction {
            SyncDirection::LeftToRight => one_way(entry, Side::Left, options),
            SyncDirection::RightToLeft => one_way(entry, Side::Right, options),
            SyncDirection::Both => both_ways(entry),
        };
        match decision {
            Decision::Nothing => {}
            Decision::Conflict => conflicts.push(entry.path.clone()),
            Decision::Copy(from) if entry.is_directory() => {
                directories.push(SyncAction::CreateDirectory {
                    side: from.other(),
                    path: entry.path.clone(),
                });
            }
            Decision::Copy(from) => copies.push(SyncAction::Copy {
                from,
                path: entry.path.clone(),
                size: entry
                    .source(from)
                    .and_then(|source| source.size)
                    .unwrap_or(0),
                modified: entry.source(from).and_then(|source| source.modified),
                case_clash: clashes.contains(&entry.path.to_lowercase()),
            }),
            // A link to a folder is removed as a link, never with the folder it points to.
            Decision::Delete(side) => deletions.push((
                entry.depth(),
                SyncAction::Delete {
                    side,
                    path: entry.path.clone(),
                    is_directory: entry.is_directory()
                        && !entry.source(side).is_some_and(|target| target.is_link),
                },
            )),
        }
    }
    deletions.sort_by_key(|(depth, action)| {
        let is_directory = matches!(
            action,
            SyncAction::Delete {
                is_directory: true,
                ..
            }
        );
        (is_directory, is_directory.then(|| usize::MAX - depth))
    });
    let mut actions: Vec<SyncAction> = deletions.into_iter().map(|(_, action)| action).collect();
    actions.extend(directories);
    actions.extend(copies);
    SyncPlan {
        actions,
        conflicts,
        rejected,
        unreadable,
    }
}

// On a side that ignores case, paths that differ only in case are one file, so copying both
// in parallel would write into the same file.
fn case_clashes(entries: &[ComparedEntry]) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut clashes = HashSet::new();
    for entry in entries {
        let folded = entry.path.to_lowercase();
        if !seen.insert(folded.clone()) {
            clashes.insert(folded);
        }
    }
    clashes
}

fn is_relevant(entry: &ComparedEntry, options: &SyncOptions) -> bool {
    let deletes = options.mode == SyncMode::Mirror && options.delete_extra;
    match options.direction {
        SyncDirection::LeftToRight => entry.left.is_some() || deletes,
        SyncDirection::RightToLeft => entry.right.is_some() || deletes,
        SyncDirection::Both => true,
    }
}

enum Decision {
    Nothing,
    Copy(Side),
    Delete(Side),
    Conflict,
}

fn one_way(entry: &ComparedEntry, source: Side, options: &SyncOptions) -> Decision {
    let status = match source {
        Side::Left => entry.status,
        Side::Right => entry.status.mirrored(),
    };
    let mirror = options.mode == SyncMode::Mirror;
    match status {
        CompareStatus::OnlyLeft | CompareStatus::NewerLeft | CompareStatus::SizeDiffers => {
            Decision::Copy(source)
        }
        CompareStatus::NewerRight if mirror => Decision::Copy(source),
        CompareStatus::OnlyRight if mirror && options.delete_extra => {
            Decision::Delete(source.other())
        }
        CompareStatus::KindDiffers => Decision::Conflict,
        CompareStatus::NewerRight
        | CompareStatus::OnlyRight
        | CompareStatus::InvalidName
        | CompareStatus::Unreadable
        | CompareStatus::Equal => Decision::Nothing,
    }
}

fn both_ways(entry: &ComparedEntry) -> Decision {
    match entry.status {
        CompareStatus::OnlyLeft | CompareStatus::NewerLeft => Decision::Copy(Side::Left),
        CompareStatus::OnlyRight | CompareStatus::NewerRight => Decision::Copy(Side::Right),
        CompareStatus::SizeDiffers | CompareStatus::KindDiffers => Decision::Conflict,
        CompareStatus::InvalidName | CompareStatus::Unreadable | CompareStatus::Equal => {
            Decision::Nothing
        }
    }
}

impl SyncPlan {
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn has_deletions(&self) -> bool {
        self.actions
            .iter()
            .any(|action| matches!(action, SyncAction::Delete { .. }))
    }

    pub fn summary(&self) -> SyncSummary {
        let mut summary = SyncSummary {
            conflicts: self.conflicts.len(),
            rejected: self.rejected.len(),
            unreadable: self.unreadable.len(),
            ..SyncSummary::default()
        };
        for action in &self.actions {
            match action {
                SyncAction::CreateDirectory { .. } => summary.directories += 1,
                SyncAction::Delete { .. } => summary.deletions += 1,
                SyncAction::Copy {
                    from: Side::Left,
                    size,
                    ..
                } => {
                    summary.to_right += 1;
                    summary.bytes_to_right += size;
                }
                SyncAction::Copy {
                    from: Side::Right,
                    size,
                    ..
                } => {
                    summary.to_left += 1;
                    summary.bytes_to_left += size;
                }
            }
        }
        summary
    }
}

impl SyncSummary {
    pub fn total_bytes(&self) -> u64 {
        self.bytes_to_right + self.bytes_to_left
    }
}

impl SyncOptions {
    #[must_use]
    pub fn with_modified_support(mut self, left: bool, right: bool) -> Self {
        let left = left || self.direction == SyncDirection::LeftToRight;
        let right = right || self.direction == SyncDirection::RightToLeft;
        self.compare = self.compare.with_modified_support(left, right);
        self
    }

    #[must_use]
    pub fn for_endpoints(self, left: &SyncEndpoint, right: &SyncEndpoint) -> Self {
        self.with_modified_support(
            left.file_system.can_set_modified(),
            right.file_system.can_set_modified(),
        )
    }

    pub fn targets_ignoring_modified(&self) -> Vec<Side> {
        let targets: &[Side] = match self.direction {
            SyncDirection::LeftToRight => &[Side::Right],
            SyncDirection::RightToLeft => &[Side::Left],
            SyncDirection::Both => &[Side::Left, Side::Right],
        };
        targets
            .iter()
            .copied()
            .filter(|side| self.compare.ignores_modified(*side))
            .collect()
    }
}

// Running

impl SyncEndpoint {
    pub fn new(file_system: Arc<dyn FileSystem>, path: impl Into<String>) -> Self {
        Self {
            file_system,
            path: path.into(),
        }
    }

    pub fn resolve(&self, relative: &str) -> Result<String> {
        relative
            .split('/')
            .filter(|part| !part.is_empty())
            .try_fold(self.path.clone(), |base, part| {
                self.file_system.child(&base, part)
            })
    }

    fn location(&self) -> Location {
        if !self.file_system.is_remote() {
            return Location {
                server: None,
                segments: local_segments(&self.path),
            };
        }
        let url = self.file_system.url(&self.path);
        let (server, path) = match url.as_deref().and_then(split_url) {
            Some((origin, path)) => (
                origin.to_string(),
                percent_decode_str(path).decode_utf8_lossy(),
            ),
            None => (
                self.file_system.label().unwrap_or_default(),
                self.path.as_str().into(),
            ),
        };
        Location {
            server: Some(server.to_lowercase()),
            segments: remote_segments(&path),
        }
    }
}

pub async fn plan(
    left: &SyncEndpoint,
    right: &SyncEndpoint,
    options: &SyncOptions,
) -> Result<SyncPlan> {
    check_separate_folders(left, right)?;
    let options = options.clone().for_endpoints(left, right);
    let entries = compare(left, right, &options.compare).await?;
    Ok(build_plan(&entries, &options))
}

pub async fn execute_plan(
    plan: &SyncPlan,
    left: &SyncEndpoint,
    right: &SyncEndpoint,
    queue: &TransferQueue,
) -> Result<Vec<JobId>> {
    execute_plan_with(plan, left, right, queue, &[]).await
}

pub async fn execute_plan_with(
    plan: &SyncPlan,
    left: &SyncEndpoint,
    right: &SyncEndpoint,
    queue: &TransferQueue,
    site_limits: &[SiteLimit],
) -> Result<Vec<JobId>> {
    check_separate_folders(left, right)?;
    let endpoint = |side: Side| match side {
        Side::Left => left,
        Side::Right => right,
    };
    let mut jobs = Vec::new();
    // Answers for all to conflicts about upper and lower case hold for this sync only.
    let run = queue.new_run();
    for action in &plan.actions {
        match action {
            SyncAction::Delete {
                side,
                path,
                is_directory,
            } => delete_entry(endpoint(*side), path, *is_directory).await?,
            SyncAction::CreateDirectory { side, path } => {
                create_directory(endpoint(*side), path).await?;
            }
            SyncAction::Copy {
                from,
                path,
                modified,
                case_clash,
                ..
            } => {
                let request = copy_request(endpoint(*from), endpoint(from.other()), path)?;
                jobs.push(queue.add_with(
                    request,
                    JobOptions {
                        policy: Some(if *case_clash {
                            ConflictPolicy::Ask
                        } else {
                            ConflictPolicy::Overwrite
                        }),
                        keep_modified: true,
                        modified: *modified,
                        site_limits: site_limits.to_vec(),
                        exclusive: case_clash.then(|| clash_key(left, right, path)),
                        // The comparison matched the names exactly, apart from these clashes.
                        case_check: if *case_clash {
                            CaseCheck::Clash
                        } else {
                            CaseCheck::Known
                        },
                        case_folders: path.matches('/').count(),
                        run: Some(run),
                    },
                ));
            }
        }
    }
    Ok(jobs)
}

// Copies of names that differ only in case run one after another, so on a target that ignores
// case the later copy finds the earlier one and asks instead of writing into it at the same time.
fn clash_key(left: &SyncEndpoint, right: &SyncEndpoint, path: &str) -> String {
    format!("{}\n{}\n{}", left.path, right.path, path.to_lowercase())
}

pub(crate) async fn delete_entry(
    target: &SyncEndpoint,
    path: &str,
    is_directory: bool,
) -> Result<()> {
    let full = target.resolve(path)?;
    let result = if is_directory {
        target.file_system.remove_directory(&full).await
    } else {
        target.file_system.remove_file(&full).await
    };
    match result {
        Err(error)
            if !matches!(
                error.kind(),
                ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound
            ) =>
        {
            Err(error)
        }
        _ => Ok(()),
    }
}

pub(crate) async fn create_directory(target: &SyncEndpoint, path: &str) -> Result<()> {
    let full = target.resolve(path)?;
    target.file_system.ensure_directory(&full).await.map(|_| ())
}

pub(crate) fn copy_request(
    source: &SyncEndpoint,
    target: &SyncEndpoint,
    path: &str,
) -> Result<TransferRequest> {
    let (directory, name) = match path.rsplit_once('/') {
        Some((parent, name)) => (target.resolve(parent)?, name),
        None => (target.path.clone(), path),
    };
    target.file_system.check_name(name)?;
    Ok(TransferRequest {
        source: Arc::clone(&source.file_system),
        source_path: source.resolve(path)?,
        target: Arc::clone(&target.file_system),
        target_directory: directory,
        target_name: Some(name.to_string()),
    })
}

// Separate folders

struct Location {
    server: Option<String>,
    segments: Vec<String>,
}

/// Refuses to synchronise a folder with itself or with a folder inside it: the outer folder lists
/// the inner one as an entry of its own, so mirroring with deletions would delete the source.
pub fn check_separate_folders(left: &SyncEndpoint, right: &SyncEndpoint) -> Result<()> {
    let (left_location, right_location) = (left.location(), right.location());
    if left_location.server != right_location.server {
        return Ok(());
    }
    let (left_segments, right_segments) = (&left_location.segments, &right_location.segments);
    let detail = if left_segments == right_segments {
        format!("{} and {} are the same folder", left.path, right.path)
    } else if right_segments.starts_with(left_segments) {
        format!("{} lies inside {}", right.path, left.path)
    } else if left_segments.starts_with(right_segments) {
        format!("{} lies inside {}", left.path, right.path)
    } else {
        return Ok(());
    };
    Err(Error::new(
        ErrorKind::Other,
        format!("cannot synchronise a folder with itself or with a folder inside it: {detail}"),
    ))
}

fn split_url(url: &str) -> Option<(&str, &str)> {
    let start = url.find("://")? + 3;
    let path = url[start..]
        .find('/')
        .map_or(url.len(), |index| start + index);
    Some(url.split_at(path))
}

fn local_segments(path: &str) -> Vec<String> {
    let path = Path::new(path);
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut segments = Vec::new();
    let mut root = 0;
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                segments.push(local_name(component.as_os_str()));
                root = segments.len();
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if segments.len() > root {
                    segments.pop();
                }
            }
            Component::Normal(name) => segments.push(local_name(name)),
        }
    }
    segments
}

// Windows and macOS ignore case by default.
fn local_name(name: &OsStr) -> String {
    let name = name.to_string_lossy();
    if cfg!(any(windows, target_os = "macos")) {
        name.to_lowercase()
    } else {
        name.into_owned()
    }
}

// Whether a server ignores case is unknown, and refusing two folders that only differ in case is
// better than deleting the source on a server that ignores it.
fn remote_segments(path: &str) -> Vec<String> {
    let mut segments = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            part => segments.push(part.to_lowercase()),
        }
    }
    segments
}

#[cfg(test)]
mod tests;
