use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Error, ErrorKind, FileSystem, Result};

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
        let seconds = match time.duration_since(UNIX_EPOCH) {
            Ok(elapsed) => i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX),
            Err(error) => -i64::try_from(error.duration().as_secs()).unwrap_or(i64::MAX),
        };
        let days = seconds.div_euclid(86_400) + 719_468;
        let remainder = seconds.rem_euclid(86_400);
        let era = days.div_euclid(146_097);
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_index + 2) / 5 + 1;
        let month = if month_index < 10 {
            month_index + 3
        } else {
            month_index - 9
        };
        let part = |value: i64| u32::try_from(value).unwrap_or_default();
        Self {
            year: year_of_era + era * 400 + i64::from(month <= 2),
            month: part(month),
            day: part(day),
            hour: part(remainder / 3600),
            minute: part(remainder % 3600 / 60),
            second: part(remainder % 60),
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

fn same(a: char, b: char, case_sensitive: bool) -> bool {
    a == b || (!case_sensitive && a.to_lowercase().eq(b.to_lowercase()))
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
                .all(|(&a, &b)| same(a, b, case_sensitive))
        })
        .map(|start| (start, start + pattern.len()))
}

fn find_wildcard(
    text: &[char],
    pattern: &[char],
    from: usize,
    case_sensitive: bool,
) -> Option<(usize, usize)> {
    (from..=text.len()).find_map(|start| {
        (start..=text.len())
            .rev()
            .find(|&end| glob(pattern, &text[start..end], case_sensitive))
            .map(|end| (start, end))
    })
}

fn glob(pattern: &[char], text: &[char], case_sensitive: bool) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some('?') => {
                p += 1;
                t += 1;
            }
            Some(&c) if same(c, text[t], case_sensitive) => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((star_p, star_t)) => {
                    p = star_p + 1;
                    t = star_t + 1;
                    star = Some((star_p, star_t + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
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
        let mut taken: HashSet<String> = self
            .others
            .iter()
            .chain(self.rows.iter().flat_map(|row| [&row.old, &row.new]))
            .map(|name| key(name))
            .collect();
        let mut temporary = 0usize;
        let mut steps = Vec::new();
        while !pending.is_empty() {
            let ready = pending.iter().position(|step| {
                let target = key(&step.to);
                pending.iter().all(|other| key(&other.from) != target)
            });
            if let Some(position) = ready {
                steps.push(pending.remove(position));
                continue;
            }
            let name = loop {
                temporary += 1;
                let candidate = format!("{TEMPORARY_PREFIX}{temporary}{TEMPORARY_SUFFIX}");
                if taken.insert(key(&candidate)) {
                    break candidate;
                }
            };
            let first = &mut pending[0];
            steps.push(RenameStep {
                from: first.from.clone(),
                to: name.clone(),
            });
            first.from = name;
        }
        steps
    }
}

// Execution

pub async fn apply_step(
    file_system: &dyn FileSystem,
    directory: &str,
    step: &RenameStep,
) -> Result<()> {
    let source = file_system.child(directory, &step.from)?;
    let target = file_system.child(directory, &step.to)?;
    if file_system.metadata(&target).await.is_ok() {
        return Err(Error::new(ErrorKind::AlreadyExists, target));
    }
    file_system.rename(&source, &target).await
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
    use crate::{EntryKind, LocalFileSystem};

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
            apply_step(&file_system, &path, step)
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
        let error = apply_step(&file_system, &path, &blocked)
            .await
            .expect_err("overwrote a file");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        let escape = RenameStep {
            from: "a.txt".into(),
            to: "../a.txt".into(),
        };
        assert!(apply_step(&file_system, &path, &escape).await.is_err());
        for step in undo_steps(&steps) {
            apply_step(&file_system, &path, &step)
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
}
