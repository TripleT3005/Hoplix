use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::file_system::differs_only_in_case;
use crate::{Error, ErrorKind, FileSystem, Result, date_time, wildcard};

// Constants

pub const DEFAULT_RENAME_PATTERN: &str = "[N][E]";
const TEMPORARY_PREFIX: &str = "hoplix-rename-";
const TEMPORARY_SUFFIX: &str = ".tmp";

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseChange {
    #[default]
    Unchanged,
    Lower,
    Upper,
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseScope {
    #[default]
    Both,
    Name,
    Extension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counter {
    pub start: u64,
    pub step: u64,
    pub padding: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenameRules {
    pub pattern: String,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub first_only: bool,
    pub case: CaseChange,
    pub case_scope: CaseScope,
    pub counter: Counter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameSource {
    pub name: String,
    pub is_directory: bool,
    pub modified: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    Unchanged,
    Ready,
    Duplicate,
    Exists,
    InvalidName,
    MissingDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRename {
    pub old: String,
    pub new: String,
    pub status: RowStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenamePlan {
    pub rows: Vec<PlannedRename>,
    pub case_insensitive: bool,
    others: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameStep {
    pub from: String,
    pub to: String,
}

// Defaults

impl Default for Counter {
    fn default() -> Self {
        Self {
            start: 1,
            step: 1,
            padding: 1,
        }
    }
}

impl Timestamp {
    pub fn utc(time: SystemTime) -> Self {
        let time = date_time::utc(date_time::unix_seconds(time)).unwrap_or_default();
        let part = |value: i8| u32::try_from(value).unwrap_or_default();
        Self {
            year: i64::from(time.year()),
            month: part(time.month()),
            day: part(time.day()),
            hour: part(time.hour()),
            minute: part(time.minute()),
            second: part(time.second()),
        }
    }
}

impl RowStatus {
    pub fn is_error(self) -> bool {
        !matches!(self, Self::Unchanged | Self::Ready)
    }

    pub fn is_conflict(self) -> bool {
        matches!(self, Self::Duplicate | Self::Exists)
    }
}

// Names

pub fn split_extension(name: &str, is_directory: bool) -> (&str, &str) {
    if is_directory {
        return (name, "");
    }
    let Some(dot) = name.rfind('.').filter(|&dot| dot > 0) else {
        return (name, "");
    };
    let stem = &name[..dot];
    let inner = stem
        .len()
        .checked_sub(4)
        .filter(|&start| start > 0 && stem.is_char_boundary(start))
        .filter(|&start| stem[start..].eq_ignore_ascii_case(".tar"));
    match inner {
        Some(start) => (&name[..start], &name[start..]),
        None => (stem, &name[dot..]),
    }
}

pub fn new_name(
    rules: &RenameRules,
    source: &RenameSource,
    index: usize,
    parent: &str,
) -> std::result::Result<String, RowStatus> {
    let pattern = if rules.pattern.trim().is_empty() {
        DEFAULT_RENAME_PATTERN
    } else {
        rules.pattern.as_str()
    };
    let built = fill_pattern(pattern, rules, source, index, parent)?;
    let replaced = replace(
        &built,
        &rules.find,
        &rules.replace,
        rules.case_sensitive,
        rules.first_only,
    );
    Ok(change_case(
        &replaced,
        source.is_directory,
        rules.case,
        rules.case_scope,
    ))
}

fn fill_pattern(
    pattern: &str,
    rules: &RenameRules,
    source: &RenameSource,
    index: usize,
    parent: &str,
) -> std::result::Result<String, RowStatus> {
    let (stem, extension) = split_extension(&source.name, source.is_directory);
    let mut output = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('[') {
        output.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            output.push_str(&rest[open..]);
            return Ok(output);
        };
        let inner = &after[..close];
        match placeholder(inner, rules, source, stem, extension, index, parent)? {
            Some(value) => output.push_str(&value),
            None => {
                output.push('[');
                output.push_str(inner);
                output.push(']');
            }
        }
        rest = &after[close + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

fn placeholder(
    inner: &str,
    rules: &RenameRules,
    source: &RenameSource,
    stem: &str,
    extension: &str,
    index: usize,
    parent: &str,
) -> std::result::Result<Option<String>, RowStatus> {
    let mut characters = inner.chars();
    let Some(letter) = characters.next() else {
        return Ok(None);
    };
    let range = characters.as_str();
    let value = match letter.to_ascii_uppercase() {
        'N' if range.is_empty() => stem.to_string(),
        'N' => match parse_range(range) {
            Some((first, last)) => slice(stem, first, last),
            None => return Ok(None),
        },
        'E' if range.is_empty() => extension.to_string(),
        'C' if range.is_empty() => counter(rules.counter, index),
        'P' if range.is_empty() => parent.to_string(),
        'D' if range.is_empty() => {
            let time = source.modified.ok_or(RowStatus::MissingDate)?;
            format!("{:04}-{:02}-{:02}", time.year, time.month, time.day)
        }
        'T' if range.is_empty() => {
            let time = source.modified.ok_or(RowStatus::MissingDate)?;
            format!("{:02}-{:02}-{:02}", time.hour, time.minute, time.second)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn parse_range(text: &str) -> Option<(usize, Option<usize>)> {
    let number = |part: &str| part.parse::<usize>().ok().filter(|&value| value > 0);
    match text.split_once('-') {
        Some((first, "")) => Some((number(first)?, None)),
        Some((first, last)) => {
            let (first, last) = (number(first)?, number(last)?);
            (first <= last).then_some((first, Some(last)))
        }
        None => {
            let first = number(text)?;
            Some((first, Some(first)))
        }
    }
}

fn slice(text: &str, first: usize, last: Option<usize>) -> String {
    let skip = first - 1;
    match last {
        Some(last) => text.chars().skip(skip).take(last - skip).collect(),
        None => text.chars().skip(skip).collect(),
    }
}

fn counter(counter: Counter, index: usize) -> String {
    let offset = u64::try_from(index)
        .unwrap_or(u64::MAX)
        .saturating_mul(counter.step);
    let value = counter.start.saturating_add(offset);
    format!("{value:0width$}", width = counter.padding.max(1))
}

pub fn folder_name(file_system: &dyn FileSystem, path: &str) -> String {
    let name = file_system.file_name(path);
    if crate::is_safe_name(name) && !name.contains(['\\', ':']) {
        name.to_string()
    } else {
        String::new()
    }
}

// Find and replace

pub fn replace(
    text: &str,
    find: &str,
    replacement: &str,
    case_sensitive: bool,
    first_only: bool,
) -> String {
    if find.is_empty() {
        return text.to_string();
    }
    let characters: Vec<char> = text.chars().collect();
    let pattern: Vec<char> = find.chars().collect();
    let wildcard = pattern.iter().any(|&c| c == '*' || c == '?');
    let mut output = String::new();
    let mut position = 0;
    let mut previous = None;
    while position <= characters.len() {
        let found = if wildcard {
            find_wildcard(&characters, &pattern, position, case_sensitive)
        } else {
            find_literal(&characters, &pattern, position, case_sensitive)
        };
        let Some((start, end)) = found else {
            break;
        };
        if start == end && Some(start) == previous {
            let Some(&next) = characters.get(start) else {
                break;
            };
            output.push(next);
            position = start + 1;
            continue;
        }
        previous = Some(end);
        output.extend(&characters[position..start]);
        output.push_str(replacement);
        if end == start {
            if let Some(&next) = characters.get(start) {
                output.push(next);
            }
            position = start + 1;
        } else {
            position = end;
        }
        if first_only {
            break;
        }
    }
    if position < characters.len() {
        output.extend(&characters[position..]);
    }
    output
}

fn find_literal(
    text: &[char],
    pattern: &[char],
    from: usize,
    case_sensitive: bool,
) -> Option<(usize, usize)> {
    let last = text.len().checked_sub(pattern.len())?;
    (from..=last)
        .find(|&start| {
            pattern
                .iter()
                .zip(&text[start..])
                .all(|(&a, &b)| wildcard::same(a, b, case_sensitive))
        })
        .map(|start| (start, start + pattern.len()))
}

fn find_wildcard(
    text: &[char],
    pattern: &[char],
    from: usize,
    case_sensitive: bool,
) -> Option<(usize, usize)> {
    // A leading `*` absorbs any prefix, so a match at a later start is also a
    // match from `from` with the same end; checking later starts only costs time.
    let last_start = if pattern.first() == Some(&'*') {
        from.min(text.len())
    } else {
        text.len()
    };
    (from..=last_start).find_map(|start| {
        (start..=text.len())
            .rev()
            .find(|&end| wildcard::matches(pattern, &text[start..end], case_sensitive))
            .map(|end| (start, end))
    })
}

// Case

pub fn change_case(name: &str, is_directory: bool, case: CaseChange, scope: CaseScope) -> String {
    if case == CaseChange::Unchanged {
        return name.to_string();
    }
    let (stem, extension) = split_extension(name, is_directory);
    let apply = |part: &str| match case {
        CaseChange::Unchanged => part.to_string(),
        CaseChange::Lower => part.to_lowercase(),
        CaseChange::Upper => part.to_uppercase(),
        CaseChange::Title => title_case(part),
    };
    let (stem, extension) = match scope {
        CaseScope::Both => (apply(stem), apply(extension)),
        CaseScope::Name => (apply(stem), extension.to_string()),
        CaseScope::Extension => (stem.to_string(), apply(extension)),
    };
    stem + &extension
}

fn title_case(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut in_word = false;
    for character in text.chars() {
        if in_word {
            output.extend(character.to_lowercase());
        } else {
            output.extend(character.to_uppercase());
        }
        in_word = character.is_alphanumeric() || character == '\'';
    }
    output
}

// Planning

pub fn plan(
    rules: &RenameRules,
    sources: &[RenameSource],
    parent: &str,
    others: &[String],
    case_insensitive: bool,
    is_valid: &dyn Fn(&str) -> bool,
) -> RenamePlan {
    let key = |name: &str| fold(name, case_insensitive);
    let mut rows: Vec<PlannedRename> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let (new, status) = match new_name(rules, source, index, parent) {
                Ok(new) if new == source.name => (new, RowStatus::Unchanged),
                Ok(new) if !is_valid(&new) => (new, RowStatus::InvalidName),
                Ok(new) => (new, RowStatus::Ready),
                Err(status) => (source.name.clone(), status),
            };
            PlannedRename {
                old: source.name.clone(),
                new,
                status,
            }
        })
        .collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for row in &rows {
        let target = if row.status.is_error() {
            &row.old
        } else {
            &row.new
        };
        *counts.entry(key(target)).or_default() += 1;
    }
    let existing: HashSet<String> = others.iter().map(|name| key(name)).collect();
    for row in rows.iter_mut().filter(|row| row.status == RowStatus::Ready) {
        let target = key(&row.new);
        if counts.get(&target).copied().unwrap_or(0) > 1 {
            row.status = RowStatus::Duplicate;
        } else if existing.contains(&target) {
            row.status = RowStatus::Exists;
        }
    }
    RenamePlan {
        rows,
        case_insensitive,
        others: others.to_vec(),
    }
}

fn fold(name: &str, case_insensitive: bool) -> String {
    if case_insensitive {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

impl RenamePlan {
    pub fn has_errors(&self) -> bool {
        self.rows.iter().any(|row| row.status.is_error())
    }

    pub fn changes(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.status == RowStatus::Ready)
            .count()
    }

    pub fn can_apply(&self) -> bool {
        !self.has_errors() && self.changes() > 0
    }

    // Takes the first step whose target is no longer the source of another pending step, and when
    // only cycles are left, moves the first pending source to a temporary name. Counting the
    // pending sources per name keeps this linear for large folders.
    pub fn steps(&self) -> Vec<RenameStep> {
        if self.has_errors() {
            return Vec::new();
        }
        let key = |name: &str| fold(name, self.case_insensitive);
        let mut pending: Vec<RenameStep> = self
            .rows
            .iter()
            .filter(|row| row.status == RowStatus::Ready)
            .map(|row| RenameStep {
                from: row.old.clone(),
                to: row.new.clone(),
            })
            .collect();
        let mut sources: Vec<String> = pending.iter().map(|step| key(&step.from)).collect();
        let mut pending_sources: HashMap<String, usize> = HashMap::new();
        let mut waiting: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, step) in pending.iter().enumerate() {
            *pending_sources.entry(sources[index].clone()).or_default() += 1;
            waiting.entry(key(&step.to)).or_default().push(index);
        }
        let mut ready: BTreeSet<usize> = waiting
            .iter()
            .filter(|(target, _)| !pending_sources.contains_key(*target))
            .flat_map(|(_, indices)| indices.iter().copied())
            .collect();
        let mut taken: HashSet<String> = self
            .others
            .iter()
            .chain(self.rows.iter().flat_map(|row| [&row.old, &row.new]))
            .map(|name| key(name))
            .collect();
        let mut done = vec![false; pending.len()];
        let mut remaining = pending.len();
        let mut first = 0;
        let mut temporary = 0usize;
        let mut steps = Vec::with_capacity(pending.len());
        while remaining > 0 {
            let index = if let Some(index) = ready.pop_first() {
                done[index] = true;
                remaining -= 1;
                steps.push(pending[index].clone());
                index
            } else {
                while done[first] {
                    first += 1;
                }
                let name = loop {
                    temporary += 1;
                    let candidate = format!("{TEMPORARY_PREFIX}{temporary}{TEMPORARY_SUFFIX}");
                    if taken.insert(key(&candidate)) {
                        break candidate;
                    }
                };
                let from = std::mem::replace(&mut pending[first].from, name.clone());
                steps.push(RenameStep { from, to: name });
                first
            };
            let freed = if done[index] {
                std::mem::take(&mut sources[index])
            } else {
                let moved = key(&pending[index].from);
                *pending_sources.entry(moved.clone()).or_default() += 1;
                std::mem::replace(&mut sources[index], moved)
            };
            if let Some(count) = pending_sources.get_mut(&freed) {
                *count -= 1;
                if *count == 0 {
                    pending_sources.remove(&freed);
                    let unblocked = waiting.get(&freed).into_iter().flatten();
                    ready.extend(unblocked.copied().filter(|&other| !done[other]));
                }
            }
        }
        steps
    }
}

// Execution

// The names in the folder of a batch, listed at most once and then kept up to date by its
// steps. Clones share the names, so one batch can carry them from step to step.
#[derive(Debug, Clone, Default)]
pub struct FolderNames(Arc<Mutex<Option<HashSet<String>>>>);

impl FolderNames {
    fn names(&self) -> std::sync::MutexGuard<'_, Option<HashSet<String>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn renamed(&self, step: &RenameStep) {
        if let Some(names) = self.names().as_mut() {
            names.remove(&step.from);
            names.insert(step.to.clone());
        }
    }
}

impl PartialEq for FolderNames {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FolderNames {}

pub async fn apply_step(
    file_system: &dyn FileSystem,
    directory: &str,
    step: &RenameStep,
    names: &FolderNames,
) -> Result<()> {
    let source = file_system.child(directory, &step.from)?;
    let target = file_system.child(directory, &step.to)?;
    if file_system.metadata(&target).await.is_ok()
        && target_is_another_entry(file_system, directory, step, names).await?
    {
        return Err(Error::new(ErrorKind::AlreadyExists, target));
    }
    file_system.rename(&source, &target).await?;
    names.renamed(step);
    Ok(())
}

// On a case-insensitive file system the target of a case-only rename is the source itself,
// so only an entry listed under exactly the new name is a real conflict.
async fn target_is_another_entry(
    file_system: &dyn FileSystem,
    directory: &str,
    step: &RenameStep,
    names: &FolderNames,
) -> Result<bool> {
    if !differs_only_in_case(&step.from, &step.to) {
        return Ok(true);
    }
    if let Some(names) = names.names().as_ref() {
        return Ok(names.contains(&step.to));
    }
    let listed: HashSet<String> = file_system
        .list(directory)
        .await?
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    let found = listed.contains(&step.to);
    *names.names() = Some(listed);
    Ok(found)
}

pub fn undo_steps(done: &[RenameStep]) -> Vec<RenameStep> {
    done.iter()
        .rev()
        .map(|step| RenameStep {
            from: step.to.clone(),
            to: step.from.clone(),
        })
        .collect()
}

pub fn current_names(rows: &[PlannedRename], done: &[RenameStep]) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|row| {
            let current = done.iter().fold(row.old.clone(), |current, step| {
                if current == step.from {
                    step.to.clone()
                } else {
                    current
                }
            });
            (current != row.old).then(|| (row.old.clone(), current))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_system::{BoxFuture, Reader, Writer};
    use crate::{Entry, EntryKind, LocalFileSystem};
    use std::sync::Mutex;

    fn file(name: &str) -> RenameSource {
        RenameSource {
            name: name.to_string(),
            is_directory: false,
            modified: Some(Timestamp {
                year: 2026,
                month: 3,
                day: 15,
                hour: 13,
                minute: 0,
                second: 7,
            }),
        }
    }

    fn folder(name: &str) -> RenameSource {
        RenameSource {
            is_directory: true,
            ..file(name)
        }
    }

    fn pattern(text: &str) -> RenameRules {
        RenameRules {
            pattern: text.to_string(),
            ..RenameRules::default()
        }
    }

    fn named(rules: &RenameRules, source: &RenameSource) -> String {
        new_name(rules, source, 0, "demo").expect("name failed")
    }

    fn valid(name: &str) -> bool {
        crate::is_safe_windows_name(name)
    }

    fn names(sources: &[&str]) -> Vec<RenameSource> {
        sources.iter().map(|name| file(name)).collect()
    }

    fn statuses(plan: &RenamePlan) -> Vec<RowStatus> {
        plan.rows.iter().map(|row| row.status).collect()
    }

    fn simulate(start: &[&str], steps: &[RenameStep], case_insensitive: bool) -> Vec<String> {
        let mut names: Vec<String> = start.iter().map(ToString::to_string).collect();
        for step in steps {
            let key = |name: &str| fold(name, case_insensitive);
            assert!(
                !names.iter().any(|name| key(name) == key(&step.to)),
                "{} already exists in {names:?}",
                step.to
            );
            let position = names
                .iter()
                .position(|name| *name == step.from)
                .expect("source missing");
            names[position].clone_from(&step.to);
        }
        names.sort();
        names
    }

    // Times

    #[test]
    fn utc_timestamps_include_the_time_of_day() {
        let at = |seconds: u64| {
            Timestamp::utc(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
        };
        let time = at(1_773_579_607);
        assert_eq!(
            (
                time.year,
                time.month,
                time.day,
                time.hour,
                time.minute,
                time.second
            ),
            (2026, 3, 15, 13, 0, 7)
        );
        let leap = at(951_782_400 + 86_399);
        assert_eq!((leap.month, leap.day, leap.second), (2, 29, 59));
    }

    // Extensions

    #[test]
    fn extensions_handle_dotfiles_folders_and_tar_archives() {
        assert_eq!(split_extension("photo.jpg", false), ("photo", ".jpg"));
        assert_eq!(
            split_extension("archive.tar.gz", false),
            ("archive", ".tar.gz")
        );
        assert_eq!(
            split_extension("ARCHIVE.TAR.XZ", false),
            ("ARCHIVE", ".TAR.XZ")
        );
        assert_eq!(split_extension(".tar.gz", false), (".tar", ".gz"));
        assert_eq!(split_extension(".bashrc", false), (".bashrc", ""));
        assert_eq!(split_extension(".config.json", false), (".config", ".json"));
        assert_eq!(split_extension("README", false), ("README", ""));
        assert_eq!(split_extension("trailing.", false), ("trailing", "."));
        assert_eq!(split_extension("v1.2", true), ("v1.2", ""));
    }

    // Placeholders

    #[test]
    fn placeholders_fill_name_extension_parent_date_and_time() {
        let source = file("report.final.pdf");
        assert_eq!(named(&pattern(""), &source), "report.final.pdf");
        assert_eq!(named(&pattern("[N][E]"), &source), "report.final.pdf");
        assert_eq!(
            named(&pattern("[P]-[N][E]"), &source),
            "demo-report.final.pdf"
        );
        assert_eq!(
            named(&pattern("[D]_[T]_[N][E]"), &source),
            "2026-03-15_13-00-07_report.final.pdf"
        );
        assert_eq!(named(&pattern("[n]-[c][e]"), &source), "report.final-1.pdf");
        assert_eq!(named(&pattern("[N1-6][E]"), &source), "report.pdf");
        assert_eq!(named(&pattern("[N8-][E]"), &source), "final.pdf");
        assert_eq!(named(&pattern("[N1][E]"), &source), "r.pdf");
        assert_eq!(named(&pattern("[N3-40]"), &source), "port.final");
        assert_eq!(
            named(&pattern("[X] [N5-2] [] [N"), &source),
            "[X] [N5-2] [] [N"
        );
        assert_eq!(named(&pattern("[N].bak"), &folder("v1.2")), "v1.2.bak");
        assert_eq!(named(&pattern("x[E]"), &file(".bashrc")), "x");
    }

    #[test]
    fn dates_without_a_modification_time_are_reported() {
        let source = RenameSource {
            modified: None,
            ..file("a.txt")
        };
        assert_eq!(
            new_name(&pattern("[D][E]"), &source, 0, "demo"),
            Err(RowStatus::MissingDate)
        );
        assert_eq!(
            new_name(&pattern("[T]"), &source, 0, "demo"),
            Err(RowStatus::MissingDate)
        );
        assert_eq!(
            new_name(&pattern("[N]"), &source, 0, "demo"),
            Ok("a".into())
        );
    }

    #[test]
    fn counters_use_start_step_and_padding() {
        let mut rules = pattern("img_[C][E]");
        rules.counter = Counter {
            start: 7,
            step: 5,
            padding: 3,
        };
        let source = file("x.png");
        let at = |index| new_name(&rules, &source, index, "demo").expect("name failed");
        assert_eq!(at(0), "img_007.png");
        assert_eq!(at(1), "img_012.png");
        assert_eq!(at(200), "img_1007.png");
        rules.counter = Counter {
            start: 0,
            step: 1,
            padding: 0,
        };
        assert_eq!(new_name(&rules, &source, 3, "demo"), Ok("img_3.png".into()));
    }

    // Find and replace

    #[test]
    fn replacing_handles_case_first_occurrence_and_wildcards() {
        assert_eq!(replace("a-b-c", "-", "_", false, false), "a_b_c");
        assert_eq!(replace("a-b-c", "-", "_", false, true), "a_b-c");
        assert_eq!(replace("IMG img", "img", "pic", false, false), "pic pic");
        assert_eq!(replace("IMG img", "img", "pic", true, false), "IMG pic");
        assert_eq!(replace("ÄRGER ärger", "ärger", "x", false, false), "x x");
        assert_eq!(replace("abc", "", "x", false, false), "abc");
        assert_eq!(replace("abc", "abcd", "x", false, false), "abc");
        assert_eq!(
            replace("IMG_0001.jpg", "IMG_*.", "photo.", false, false),
            "photo.jpg"
        );
        assert_eq!(replace("a1b22c", "?", "#", false, true), "#1b22c");
        assert_eq!(replace("a1b2", "?", "#", false, false), "####");
        assert_eq!(replace("x (1) y (2)", "(?)", "", false, false), "x  y ");
        assert_eq!(replace("abc", "*", "z", false, false), "z");
        assert_eq!(replace("", "*", "z", false, false), "z");
        assert_eq!(replace("a (1) b (1)", "* (1)", "", false, false), "");
        assert_eq!(replace("a (1) b (1)", "* (1)", "", false, true), "");
        assert_eq!(replace("a (1) b", "* (1)", "", false, false), " b");
        assert_eq!(replace("abc", "*c", "x", false, false), "x");
        assert_eq!(replace("ABC", "*b", "x", false, false), "xC");
        assert_eq!(replace("ABC", "*b", "x", true, false), "ABC");
        assert_eq!(replace("photo.jpg", "* (1)", "", false, false), "photo.jpg");
        assert_eq!(replace("photo.jpg", "*?x", "", false, false), "photo.jpg");
    }

    #[test]
    fn leading_star_search_finds_the_same_matches_as_checking_every_start() {
        fn every_start(text: &[char], pattern: &[char], from: usize) -> Option<(usize, usize)> {
            (from..=text.len()).find_map(|start| {
                (start..=text.len())
                    .rev()
                    .find(|&end| wildcard::matches(pattern, &text[start..end], false))
                    .map(|end| (start, end))
            })
        }
        let texts = ["", "a", "abc", "a (1) b (1)", "IMG_0001 (2).jpg", "xyxyx"];
        let patterns = ["*", "**", "*a", "*b*", "* (?)", "*(1)", "*y?", "*z", "*?"];
        for text in texts {
            let text: Vec<char> = text.chars().collect();
            for pattern in patterns {
                let pattern: Vec<char> = pattern.chars().collect();
                for from in 0..=text.len() {
                    assert_eq!(
                        find_wildcard(&text, &pattern, from, false),
                        every_start(&text, &pattern, from),
                        "{pattern:?} in {text:?} from {from}"
                    );
                }
            }
        }
    }

    // Case

    #[test]
    fn case_changes_apply_to_name_extension_or_both() {
        let change = |name: &str, case, scope| change_case(name, false, case, scope);
        assert_eq!(
            change("My Photo.JPG", CaseChange::Lower, CaseScope::Both),
            "my photo.jpg"
        );
        assert_eq!(
            change("My Photo.JPG", CaseChange::Lower, CaseScope::Extension),
            "My Photo.jpg"
        );
        assert_eq!(
            change("My Photo.JPG", CaseChange::Upper, CaseScope::Name),
            "MY PHOTO.JPG"
        );
        assert_eq!(
            change(
                "the QUICK-brown_fox's.TXT",
                CaseChange::Title,
                CaseScope::Name
            ),
            "The Quick-Brown_Fox's.TXT"
        );
        assert_eq!(
            change("backup.TAR.GZ", CaseChange::Lower, CaseScope::Extension),
            "backup.tar.gz"
        );
        assert_eq!(
            change("x.txt", CaseChange::Unchanged, CaseScope::Both),
            "x.txt"
        );
        assert_eq!(
            change_case("Docs.Old", true, CaseChange::Upper, CaseScope::Extension),
            "Docs.Old"
        );
    }

    #[test]
    fn rules_combine_pattern_replacement_and_case() {
        let rules = RenameRules {
            pattern: "[N]_[C][E]".to_string(),
            find: "holiday".to_string(),
            replace: "trip".to_string(),
            case: CaseChange::Upper,
            case_scope: CaseScope::Extension,
            counter: Counter {
                start: 1,
                step: 1,
                padding: 2,
            },
            ..RenameRules::default()
        };
        assert_eq!(
            new_name(&rules, &file("Holiday.jpg"), 2, "demo"),
            Ok("trip_03.JPG".into())
        );
    }

    // Validation

    #[test]
    fn plans_report_unchanged_invalid_duplicate_and_existing_names() {
        let rules = RenameRules {
            find: "a".to_string(),
            replace: "b".to_string(),
            ..RenameRules::default()
        };
        let sources = names(&["a.txt", "b.log", "c.txt", "x.a"]);
        let others = vec!["b.txt".to_string()];
        let plan = plan(&rules, &sources, "demo", &others, false, &valid);
        assert_eq!(
            statuses(&plan),
            vec![
                RowStatus::Exists,
                RowStatus::Unchanged,
                RowStatus::Unchanged,
                RowStatus::Ready
            ]
        );
        assert!(plan.has_errors());
        assert!(!plan.can_apply());
        assert!(plan.steps().is_empty());

        let duplicate = pattern("same[E]");
        let plan = super::plan(
            &duplicate,
            &names(&["a.txt", "b.txt", "c.log"]),
            "demo",
            &[],
            false,
            &valid,
        );
        assert_eq!(
            statuses(&plan),
            vec![RowStatus::Duplicate, RowStatus::Duplicate, RowStatus::Ready]
        );

        let invalid = pattern("[N]:[E]");
        let plan = super::plan(&invalid, &names(&["a.txt"]), "demo", &[], false, &valid);
        assert_eq!(statuses(&plan), vec![RowStatus::InvalidName]);
        let empty = RenameRules {
            find: "*".to_string(),
            ..RenameRules::default()
        };
        let plan = super::plan(&empty, &names(&["a.txt"]), "demo", &[], false, &valid);
        assert_eq!(statuses(&plan), vec![RowStatus::InvalidName]);
    }

    #[test]
    fn unchanged_rows_block_targets_and_case_insensitive_names_collide() {
        let rules = RenameRules {
            find: "2".to_string(),
            replace: "1".to_string(),
            ..RenameRules::default()
        };
        let plan = plan(&rules, &names(&["a1", "a2"]), "demo", &[], false, &valid);
        assert_eq!(
            statuses(&plan),
            vec![RowStatus::Unchanged, RowStatus::Duplicate]
        );

        let upper = RenameRules {
            case: CaseChange::Upper,
            ..RenameRules::default()
        };
        let others = vec!["B.TXT".to_string()];
        let sensitive = super::plan(&upper, &names(&["b.txt"]), "demo", &others, false, &valid);
        assert_eq!(statuses(&sensitive), vec![RowStatus::Exists]);
        let insensitive = super::plan(&upper, &names(&["a.txt"]), "demo", &others, true, &valid);
        assert_eq!(statuses(&insensitive), vec![RowStatus::Ready]);
        let others = vec!["b.TXT".to_string()];
        let clash = super::plan(&upper, &names(&["b.txt"]), "demo", &others, true, &valid);
        assert_eq!(statuses(&clash), vec![RowStatus::Exists]);
    }

    // Steps

    #[test]
    fn steps_order_chains_and_break_cycles_with_temporary_names() {
        let rules = pattern("[N]");
        let mut plan = super::plan(&rules, &names(&["a", "b", "c"]), "demo", &[], false, &valid);
        let set = |plan: &mut RenamePlan, targets: &[&str]| {
            for (row, target) in plan.rows.iter_mut().zip(targets) {
                row.new = (*target).to_string();
                row.status = if row.new == row.old {
                    RowStatus::Unchanged
                } else {
                    RowStatus::Ready
                };
            }
        };

        set(&mut plan, &["b", "c", "d"]);
        let steps = plan.steps();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].from, "c");
        assert_eq!(simulate(&["a", "b", "c"], &steps, false), ["b", "c", "d"]);

        set(&mut plan, &["b", "a", "c"]);
        let steps = plan.steps();
        assert_eq!(steps.len(), 3);
        assert!(steps[0].to.starts_with(TEMPORARY_PREFIX));
        assert_eq!(simulate(&["a", "b", "c"], &steps, false), ["a", "b", "c"]);

        set(&mut plan, &["c", "a", "b"]);
        let steps = plan.steps();
        assert_eq!(steps.len(), 4);
        assert_eq!(simulate(&["a", "b", "c"], &steps, false), ["a", "b", "c"]);
        let undone = undo_steps(&steps);
        let mut back = simulate(&["a", "b", "c"], &steps, false);
        back.sort();
        assert_eq!(simulate(&["a", "b", "c"], &undone, false), back);
    }

    #[test]
    fn long_chains_are_ordered_from_the_free_end() {
        let count = 1_000;
        let old: Vec<String> = (0..count)
            .map(|index| format!("file{index:04}.txt"))
            .collect();
        let mut plan = plan(
            &RenameRules::default(),
            &old.iter().map(|name| file(name)).collect::<Vec<_>>(),
            "demo",
            &[],
            true,
            &valid,
        );
        for (index, row) in plan.rows.iter_mut().enumerate() {
            row.new = format!("FILE{:04}.txt", index + 1);
            row.status = RowStatus::Ready;
        }
        let steps = plan.steps();
        assert_eq!(steps.len(), count);
        assert_eq!(steps[0].from, "file0999.txt");
        let start: Vec<&str> = old.iter().map(String::as_str).collect();
        let renamed = simulate(&start, &steps, true);
        assert_eq!(renamed[0], "FILE0001.txt");
        assert_eq!(renamed[count - 1], "FILE1000.txt");
    }

    #[test]
    fn case_only_renames_use_a_temporary_name_on_case_insensitive_systems() {
        let upper = RenameRules {
            case: CaseChange::Upper,
            ..RenameRules::default()
        };
        let others = vec![format!("{TEMPORARY_PREFIX}1{TEMPORARY_SUFFIX}")];
        let plan = plan(&upper, &names(&["a.txt"]), "demo", &others, true, &valid);
        let steps = plan.steps();
        assert_eq!(
            steps,
            vec![
                RenameStep {
                    from: "a.txt".into(),
                    to: format!("{TEMPORARY_PREFIX}2{TEMPORARY_SUFFIX}"),
                },
                RenameStep {
                    from: format!("{TEMPORARY_PREFIX}2{TEMPORARY_SUFFIX}"),
                    to: "A.TXT".into(),
                },
            ]
        );
        let sensitive = super::plan(&upper, &names(&["a.txt"]), "demo", &[], false, &valid);
        assert_eq!(sensitive.steps().len(), 1);
    }

    #[test]
    fn current_names_follow_the_done_steps() {
        let rows = vec![
            PlannedRename {
                old: "a".into(),
                new: "b".into(),
                status: RowStatus::Ready,
            },
            PlannedRename {
                old: "b".into(),
                new: "a".into(),
                status: RowStatus::Ready,
            },
        ];
        let done = vec![
            RenameStep {
                from: "a".into(),
                to: "t".into(),
            },
            RenameStep {
                from: "b".into(),
                to: "a".into(),
            },
        ];
        assert_eq!(
            current_names(&rows, &done),
            vec![("a".into(), "t".into()), ("b".into(), "a".into())]
        );
    }

    // Execution

    #[tokio::test]
    async fn steps_run_on_the_local_file_system_and_can_be_undone() {
        let directory = std::env::temp_dir().join(format!("hoplix-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        for name in ["a.txt", "b.txt", "keep.txt"] {
            std::fs::write(directory.join(name), name).expect("writing failed");
        }
        let path = directory.to_string_lossy().into_owned();
        let file_system = LocalFileSystem;
        let rules = RenameRules {
            find: "a".to_string(),
            replace: "b".to_string(),
            ..RenameRules::default()
        };
        let mut plan = plan(
            &rules,
            &names(&["a.txt", "b.txt"]),
            "demo",
            &["keep.txt".to_string()],
            cfg!(windows),
            &|name| file_system.check_name(name).is_ok(),
        );
        plan.rows[1].new = "a.txt".to_string();
        plan.rows[1].status = RowStatus::Ready;
        plan.rows[0].status = RowStatus::Ready;
        let steps = plan.steps();
        for step in &steps {
            apply_step(&file_system, &path, step, &FolderNames::default())
                .await
                .expect("renaming failed");
        }
        assert_eq!(
            std::fs::read_to_string(directory.join("b.txt")).expect("reading failed"),
            "a.txt"
        );
        let blocked = RenameStep {
            from: "a.txt".into(),
            to: "keep.txt".into(),
        };
        let error = apply_step(&file_system, &path, &blocked, &FolderNames::default())
            .await
            .expect_err("overwrote a file");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        let escape = RenameStep {
            from: "a.txt".into(),
            to: "../a.txt".into(),
        };
        assert!(
            apply_step(&file_system, &path, &escape, &FolderNames::default())
                .await
                .is_err()
        );
        for step in undo_steps(&steps) {
            apply_step(&file_system, &path, &step, &FolderNames::default())
                .await
                .expect("undo failed");
        }
        assert_eq!(
            std::fs::read_to_string(directory.join("a.txt")).expect("reading failed"),
            "a.txt"
        );
        let entries = file_system.list(&path).await.expect("listing failed");
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.kind == EntryKind::File));
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    // Fake file system

    #[derive(Debug)]
    struct Folder {
        case_insensitive: bool,
        names: Mutex<Vec<String>>,
        listings: std::sync::atomic::AtomicUsize,
    }

    impl Folder {
        fn new(case_insensitive: bool, names: &[&str]) -> Self {
            Self {
                case_insensitive,
                names: Mutex::new(names.iter().map(ToString::to_string).collect()),
                listings: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn position(&self, path: &str) -> Option<usize> {
            let name = path.trim_start_matches('/');
            let matches = |existing: &String| {
                if self.case_insensitive {
                    existing.to_lowercase() == name.to_lowercase()
                } else {
                    existing == name
                }
            };
            self.names
                .lock()
                .expect("poisoned")
                .iter()
                .position(matches)
        }

        fn names(&self) -> Vec<String> {
            self.names.lock().expect("poisoned").clone()
        }
    }

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.to_string(),
            kind: EntryKind::File,
            size: Some(1),
            modified: None,
            is_link: false,
            permissions: None,
            owner: None,
        }
    }

    fn unsupported<T>() -> BoxFuture<'static, Result<T>> {
        Box::pin(async { Err(Error::new(ErrorKind::Unsupported, "fake")) })
    }

    impl FileSystem for Folder {
        fn label(&self) -> Option<String> {
            Some("folder".to_string())
        }

        fn home(&self) -> BoxFuture<'_, Result<String>> {
            Box::pin(async { Ok("/".to_string()) })
        }

        fn list(&self, _path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
            self.listings
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let entries = self.names().iter().map(|name| entry(name)).collect();
            Box::pin(async move { Ok(entries) })
        }

        fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
            let found = self.position(path).map(|index| entry(&self.names()[index]));
            let path = path.to_string();
            Box::pin(async move { found.ok_or_else(|| Error::new(ErrorKind::NotFound, path)) })
        }

        fn create_directory(&self, _path: &str) -> BoxFuture<'_, Result<()>> {
            unsupported()
        }

        fn remove_file(&self, _path: &str) -> BoxFuture<'_, Result<()>> {
            unsupported()
        }

        fn remove_directory(&self, _path: &str) -> BoxFuture<'_, Result<()>> {
            unsupported()
        }

        fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, Result<()>> {
            let result = match self.position(from) {
                Some(index) => {
                    self.names.lock().expect("poisoned")[index] =
                        to.trim_start_matches('/').to_string();
                    Ok(())
                }
                None => Err(Error::new(ErrorKind::NotFound, from)),
            };
            Box::pin(async move { result })
        }

        fn open_read(&self, _path: &str, _offset: u64) -> BoxFuture<'_, Result<Reader>> {
            unsupported()
        }

        fn open_write(&self, _path: &str, _offset: u64) -> BoxFuture<'_, Result<Writer>> {
            unsupported()
        }

        fn join(&self, base: &str, name: &str) -> String {
            crate::posix_path::join(base, name)
        }

        fn parent(&self, path: &str) -> Option<String> {
            crate::posix_path::parent(path)
        }
    }

    #[tokio::test]
    async fn case_only_steps_rename_the_source_on_case_insensitive_servers() {
        let server = Folder::new(true, &["a.txt", "other.txt"]);
        let step = RenameStep {
            from: "a.txt".into(),
            to: "A.txt".into(),
        };
        apply_step(&server, "/", &step, &FolderNames::default())
            .await
            .expect("renaming failed");
        assert_eq!(server.names(), ["A.txt", "other.txt"]);
        let blocked = RenameStep {
            from: "A.txt".into(),
            to: "OTHER.txt".into(),
        };
        let error = apply_step(&server, "/", &blocked, &FolderNames::default())
            .await
            .expect_err("overwrote a file");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    }

    #[tokio::test]
    async fn case_only_steps_keep_a_differently_cased_entry_on_case_sensitive_servers() {
        let server = Folder::new(false, &["a.txt", "A.txt"]);
        let step = RenameStep {
            from: "a.txt".into(),
            to: "A.txt".into(),
        };
        let error = apply_step(&server, "/", &step, &FolderNames::default())
            .await
            .expect_err("overwrote a file");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(server.names(), ["a.txt", "A.txt"]);
    }

    #[tokio::test]
    async fn a_batch_lists_a_case_insensitive_server_folder_once() {
        let names = ["a.txt", "b.txt", "c.txt", "d.txt", "other.txt"];
        let server = Folder::new(true, &names);
        let folder_names = FolderNames::default();
        let steps = ["a.txt", "b.txt", "c.txt", "d.txt"].map(|name| RenameStep {
            from: name.into(),
            to: name.to_uppercase(),
        });
        for step in &steps {
            apply_step(&server, "/", step, &folder_names)
                .await
                .expect("renaming failed");
        }
        assert_eq!(
            server.names(),
            ["A.TXT", "B.TXT", "C.TXT", "D.TXT", "other.txt"]
        );
        assert_eq!(
            server.listings.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        // The kept names still tell a real conflict from the entry itself.
        let back = RenameStep {
            from: "A.TXT".into(),
            to: "a.txt".into(),
        };
        apply_step(&server, "/", &back, &folder_names)
            .await
            .expect("renaming back failed");
        let blocked = RenameStep {
            from: "a.txt".into(),
            to: "B.TXT".into(),
        };
        let error = apply_step(&server, "/", &blocked, &folder_names)
            .await
            .expect_err("overwrote a file");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            server.listings.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
    }
}
