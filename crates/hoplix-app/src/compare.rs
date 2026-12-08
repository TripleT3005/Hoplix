use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use hoplix_core::{
    CompareOptions, CompareStatus, ComparedEntry, Entry, Error, JobId, Pattern, SyncDirection,
    SyncMode, SyncOptions, SyncPlan, build_plan, compare_entries, refine,
};
use iced::Task;

use crate::app::{Dialog, Hoplix, Message, Tab, TabId};
use crate::transfers::same_file_system;
use crate::ui;

// Constants

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    OnlyHere,
    NewerHere,
    OlderHere,
    SizeDiffers,
    KindDiffers,
    InvalidName,
    Unreadable,
    ContentDiffers,
    Equal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub left: TabId,
    pub right: TabId,
    pub recursive: bool,
    pub only_differences: bool,
    pub loading: bool,
    pub error: Option<Error>,
    pub statuses: HashMap<String, CompareStatus>,
    pub changed_folders: HashSet<String>,
    request: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub only_left: usize,
    pub only_right: usize,
    pub newer_left: usize,
    pub newer_right: usize,
    pub different: usize,
    pub equal: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncDialog {
    pub left: TabId,
    pub right: TabId,
    pub left_title: String,
    pub right_title: String,
    pub direction: SyncDirection,
    pub mode: SyncMode,
    pub delete_extra: bool,
    pub recursive: bool,
    pub size_only: bool,
    pub skip_hidden: bool,
    pub exclude: String,
    pub confirm_deletions: bool,
    pub entries: Option<Vec<ComparedEntry>>,
    pub error: Option<Error>,
    pub left_keeps_modified: bool,
    pub right_keeps_modified: bool,
    recursive_entries: bool,
    request: u64,
    plan: Option<SyncPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningSync {
    tabs: [TabId; 2],
    jobs: Option<Vec<JobId>>,
    settled: usize,
    // Jobs removed from the list no longer run, so they count as done; the value says whether
    // they completed.
    removed: HashMap<JobId, bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompareState {
    pub comparison: Option<Comparison>,
    running: Option<RunningSync>,
}

#[derive(Debug, Clone)]
pub enum CompareMessage {
    Toggle,
    With(TabId),
    Stop,
    OnlyDifferences(bool),
    Recursive(bool),
    Compared(u64, Result<Vec<ComparedEntry>, Error>),
    OpenSync,
    Direction(SyncDirection),
    Mode(SyncMode),
    DeleteExtra(bool),
    SyncRecursive(bool),
    SizeOnly(bool),
    SkipHidden(bool),
    Exclude(String),
    ConfirmDeletions(bool),
    SyncCompared(u64, Result<Vec<ComparedEntry>, Error>),
    SyncStarted(Result<Vec<JobId>, Error>),
}

// Marks

impl Mark {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::OnlyHere => "+",
            Self::NewerHere => "»",
            Self::OlderHere => "«",
            Self::SizeDiffers => "≠",
            Self::KindDiffers | Self::InvalidName | Self::Unreadable => "!",
            Self::ContentDiffers => "•",
            Self::Equal => "",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::OnlyHere => "compare.mark.only_here",
            Self::NewerHere => "compare.mark.newer",
            Self::OlderHere => "compare.mark.older",
            Self::SizeDiffers => "compare.mark.size",
            Self::KindDiffers => "compare.mark.kind",
            Self::InvalidName => "compare.mark.invalid_name",
            Self::Unreadable => "compare.mark.unreadable",
            Self::ContentDiffers => "compare.mark.content",
            Self::Equal => "compare.mark.equal",
        }
    }
}

impl Comparison {
    fn new(left: TabId, right: TabId, recursive: bool, only_differences: bool) -> Self {
        Self {
            left,
            right,
            recursive,
            only_differences,
            loading: true,
            error: None,
            statuses: HashMap::new(),
            changed_folders: HashSet::new(),
            request: next_request(),
        }
    }

    pub fn involves(&self, tab: TabId) -> bool {
        self.left == tab || self.right == tab
    }

    pub fn mark(&self, tab: TabId, entry: &Entry) -> Option<Mark> {
        let status = *self.statuses.get(&entry.name)?;
        let status = if tab == self.left {
            status
        } else if tab == self.right {
            status.mirrored()
        } else {
            return None;
        };
        Some(match status {
            CompareStatus::OnlyLeft | CompareStatus::OnlyRight => Mark::OnlyHere,
            CompareStatus::NewerLeft => Mark::NewerHere,
            CompareStatus::NewerRight => Mark::OlderHere,
            CompareStatus::SizeDiffers => Mark::SizeDiffers,
            CompareStatus::KindDiffers => Mark::KindDiffers,
            CompareStatus::InvalidName => Mark::InvalidName,
            CompareStatus::Unreadable => Mark::Unreadable,
            CompareStatus::Equal if self.changed_folders.contains(&entry.name) => {
                Mark::ContentDiffers
            }
            CompareStatus::Equal => Mark::Equal,
        })
    }

    pub fn hides(&self, tab: TabId, entry: &Entry) -> bool {
        self.only_differences
            && self.mark(tab, entry) == Some(Mark::Equal)
            && (self.recursive || !entry.is_directory())
    }

    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for (name, status) in &self.statuses {
            match status {
                CompareStatus::OnlyLeft => counts.only_left += 1,
                CompareStatus::OnlyRight => counts.only_right += 1,
                CompareStatus::NewerLeft => counts.newer_left += 1,
                CompareStatus::NewerRight => counts.newer_right += 1,
                CompareStatus::SizeDiffers
                | CompareStatus::KindDiffers
                | CompareStatus::InvalidName
                | CompareStatus::Unreadable => counts.different += 1,
                CompareStatus::Equal if self.changed_folders.contains(name) => {
                    counts.different += 1;
                }
                CompareStatus::Equal => counts.equal += 1,
            }
        }
        counts
    }

    fn apply(&mut self, entries: &[ComparedEntry]) {
        self.statuses = entries
            .iter()
            .filter(|entry| !entry.path.contains('/'))
            .map(|entry| (entry.name.clone(), entry.status))
            .collect();
        self.changed_folders = entries
            .iter()
            .filter(|entry| entry.status.is_difference())
            .filter_map(|entry| entry.path.split_once('/'))
            .map(|(top, _)| top.to_string())
            .collect();
        self.loading = false;
        self.error = None;
    }
}

// Sync dialog

impl SyncDialog {
    pub fn compare_options(&self) -> CompareOptions {
        CompareOptions {
            recursive: self.recursive,
            size_only: self.size_only,
            skip_hidden: self.skip_hidden,
            exclude: Pattern::parse_list(&self.exclude),
            ..CompareOptions::default()
        }
    }

    pub fn can_delete(&self) -> bool {
        self.mode == SyncMode::Mirror && self.direction != SyncDirection::Both
    }

    pub fn options(&self) -> SyncOptions {
        SyncOptions {
            compare: self.compare_options(),
            direction: self.direction,
            mode: self.mode,
            delete_extra: self.delete_extra && self.can_delete(),
        }
        .with_modified_support(self.left_keeps_modified, self.right_keeps_modified)
    }

    pub fn plan(&self) -> Option<&SyncPlan> {
        self.plan.as_ref()
    }

    fn replan(&mut self) {
        let options = self.options();
        self.plan = self
            .entries
            .as_ref()
            .map(|entries| build_plan(&refine(entries, &options.compare), &options));
    }

    pub fn can_start(&self) -> bool {
        self.plan().is_some_and(|plan| {
            !plan.is_empty() && (!plan.has_deletions() || self.confirm_deletions)
        })
    }

    fn needs_listing(&self) -> bool {
        self.entries.is_none() || (self.recursive && !self.recursive_entries)
    }
}

// Messages

impl Hoplix {
    pub(crate) fn update_compare(&mut self, message: CompareMessage) -> Task<Message> {
        match message {
            CompareMessage::Toggle => {
                if self.compare.comparison.is_some() {
                    self.compare.comparison = None;
                    return Task::none();
                }
                return match self.compare_pair() {
                    Some((left, right)) => self.start_comparison(left, right),
                    None => {
                        self.notice = Some(self.strings.get("compare.choose").to_string());
                        Task::none()
                    }
                };
            }
            CompareMessage::With(other) => {
                let Some(focused) = self.focused_tab().map(|tab| tab.id) else {
                    return Task::none();
                };
                return self.start_comparison(focused, other);
            }
            CompareMessage::Stop => self.compare.comparison = None,
            CompareMessage::OnlyDifferences(value) => {
                if let Some(comparison) = &mut self.compare.comparison {
                    comparison.only_differences = value;
                }
            }
            CompareMessage::Recursive(value) => {
                if let Some(comparison) = &mut self.compare.comparison {
                    comparison.recursive = value;
                    return self.recompare();
                }
            }
            CompareMessage::Compared(request, result) => {
                if let Some(comparison) = &mut self.compare.comparison
                    && comparison.request == request
                {
                    match result {
                        Ok(entries) => comparison.apply(&entries),
                        Err(error) => {
                            comparison.loading = false;
                            comparison.error = Some(error);
                        }
                    }
                }
            }
            CompareMessage::OpenSync => return self.open_sync(),
            CompareMessage::SyncCompared(request, result) => {
                if let Some(dialog) = self.sync_dialog_mut()
                    && dialog.request == request
                {
                    match result {
                        Ok(entries) => {
                            dialog.recursive_entries = dialog.recursive;
                            dialog.entries = Some(entries);
                            dialog.error = None;
                            dialog.replan();
                        }
                        Err(error) => dialog.error = Some(error),
                    }
                }
            }
            CompareMessage::SyncStarted(result) => return self.sync_started(result),
            message => return self.edit_sync(message),
        }
        Task::none()
    }

    fn edit_sync(&mut self, message: CompareMessage) -> Task<Message> {
        let Some(dialog) = self.sync_dialog_mut() else {
            return Task::none();
        };
        dialog.confirm_deletions = false;
        match message {
            CompareMessage::Direction(direction) => dialog.direction = direction,
            CompareMessage::Mode(mode) => dialog.mode = mode,
            CompareMessage::DeleteExtra(value) => dialog.delete_extra = value,
            CompareMessage::SizeOnly(value) => dialog.size_only = value,
            CompareMessage::SkipHidden(value) => dialog.skip_hidden = value,
            CompareMessage::Exclude(text) => dialog.exclude = text,
            CompareMessage::ConfirmDeletions(value) => {
                dialog.confirm_deletions = value;
                return Task::none();
            }
            CompareMessage::SyncRecursive(value) => {
                dialog.recursive = value;
                dialog.replan();
                return self.list_for_sync();
            }
            _ => {}
        }
        dialog.replan();
        Task::none()
    }

    // Comparing

    pub(crate) fn compare_pair(&self) -> Option<(TabId, TabId)> {
        if let Some(comparison) = &self.compare.comparison {
            return Some((comparison.left, comparison.right));
        }
        if self.panes.len() > 1 {
            let left = self.panes[0].active_tab()?.id;
            let right = self.panes[1].active_tab()?.id;
            return Some((left, right));
        }
        let focused = self.focused_tab()?.id;
        match self.comparison_partners(focused).as_slice() {
            [(other, _)] => Some((focused, *other)),
            _ => None,
        }
    }

    fn start_comparison(&mut self, left: TabId, right: TabId) -> Task<Message> {
        if left == right {
            return Task::none();
        }
        let (recursive, only_differences) = self
            .compare
            .comparison
            .as_ref()
            .map_or((false, false), |old| (old.recursive, old.only_differences));
        self.compare.comparison = Some(Comparison::new(left, right, recursive, only_differences));
        self.notice = None;
        self.recompare()
    }

    pub(crate) fn tab_listed(&mut self, id: TabId) -> Task<Message> {
        if self
            .compare
            .comparison
            .as_ref()
            .is_some_and(|comparison| comparison.involves(id))
        {
            return self.recompare();
        }
        Task::none()
    }

    pub(crate) fn active_tabs(&self) -> Vec<Option<TabId>> {
        self.panes
            .iter()
            .map(|pane| pane.active_tab().map(|tab| tab.id))
            .collect()
    }

    pub(crate) fn follow_active_tabs(&mut self, before: &[Option<TabId>]) -> Option<Task<Message>> {
        let Some(comparison) = &self.compare.comparison else {
            return None;
        };
        let original = (comparison.left, comparison.right);
        let (mut left, mut right) = original;
        for (previous, current) in before.iter().zip(self.active_tabs()) {
            let (Some(previous), Some(current)) = (*previous, current) else {
                continue;
            };
            if previous == current || current == left || current == right {
                continue;
            }
            if previous == left {
                left = current;
            } else if previous == right {
                right = current;
            }
        }
        if left == right || self.tab_by_id(left).is_none() || self.tab_by_id(right).is_none() {
            self.compare.comparison = None;
            return None;
        }
        if (left, right) == original {
            return None;
        }
        Some(self.start_comparison(left, right))
    }

    fn recompare(&mut self) -> Task<Message> {
        let Some(comparison) = &self.compare.comparison else {
            return Task::none();
        };
        let (left_id, right_id, recursive) =
            (comparison.left, comparison.right, comparison.recursive);
        let (Some(left), Some(right)) = (self.tab_by_id(left_id), self.tab_by_id(right_id)) else {
            self.compare.comparison = None;
            return Task::none();
        };
        if !left.is_ready() || !right.is_ready() {
            return Task::none();
        }
        if !recursive {
            let options = CompareOptions::default().with_modified_support(
                left.file_system.can_set_modified(),
                right.file_system.can_set_modified(),
            );
            let entries = compare_entries("", &left.entries, &right.entries, &options);
            if let Some(comparison) = &mut self.compare.comparison {
                // A recursive comparison that is still running must not overwrite this one.
                comparison.request = next_request();
                comparison.apply(&entries);
            }
            return Task::none();
        }
        let (left, right) = (left.endpoint(), right.endpoint());
        let request = next_request();
        if let Some(comparison) = &mut self.compare.comparison {
            comparison.request = request;
            comparison.loading = true;
        }
        let options = CompareOptions {
            recursive: true,
            ..CompareOptions::default()
        }
        .for_endpoints(&left, &right);
        Task::perform(
            async move { hoplix_core::compare(&left, &right, &options).await },
            move |result| Message::Compare(CompareMessage::Compared(request, result)),
        )
    }

    // Synchronising

    fn open_sync(&mut self) -> Task<Message> {
        let Some((left, right)) = self.compare_pair() else {
            self.notice = Some(self.strings.get("compare.choose").to_string());
            return Task::none();
        };
        let (Some(left_tab), Some(right_tab)) = (self.tab_by_id(left), self.tab_by_id(right))
        else {
            return Task::none();
        };
        if !left_tab.is_ready() || !right_tab.is_ready() {
            return Task::none();
        }
        if same_file_system(&left_tab.file_system, &right_tab.file_system)
            && left_tab.path == right_tab.path
        {
            self.notice = Some(self.strings.get("transfer.same_folder").to_string());
            return Task::none();
        }
        let dialog = SyncDialog {
            left,
            right,
            left_title: ui::tab_title(left_tab),
            right_title: ui::tab_title(right_tab),
            direction: SyncDirection::LeftToRight,
            mode: SyncMode::Update,
            delete_extra: false,
            recursive: self
                .compare
                .comparison
                .as_ref()
                .is_some_and(|comparison| comparison.recursive),
            size_only: false,
            skip_hidden: false,
            exclude: String::new(),
            confirm_deletions: false,
            entries: None,
            error: None,
            left_keeps_modified: left_tab.file_system.can_set_modified(),
            right_keeps_modified: right_tab.file_system.can_set_modified(),
            recursive_entries: false,
            request: 0,
            plan: None,
        };
        self.palette = None;
        self.dialog = Some(Dialog::Sync(Box::new(dialog)));
        self.list_for_sync()
    }

    fn list_for_sync(&mut self) -> Task<Message> {
        let Some(dialog) = self.sync_dialog() else {
            return Task::none();
        };
        if !dialog.needs_listing() {
            return Task::none();
        }
        let recursive = dialog.recursive;
        let (Some(left), Some(right)) = (self.tab_by_id(dialog.left), self.tab_by_id(dialog.right))
        else {
            return Task::none();
        };
        let (left, right) = (left.endpoint(), right.endpoint());
        let request = next_request();
        if let Some(dialog) = self.sync_dialog_mut() {
            dialog.request = request;
            dialog.entries = None;
            dialog.error = None;
            dialog.plan = None;
        }
        let options = CompareOptions {
            recursive,
            ..CompareOptions::default()
        };
        Task::perform(
            async move { hoplix_core::compare(&left, &right, &options).await },
            move |result| Message::Compare(CompareMessage::SyncCompared(request, result)),
        )
    }

    pub(crate) fn start_sync(&mut self) -> Task<Message> {
        let Some(dialog) = self.sync_dialog().cloned() else {
            return Task::none();
        };
        let Some(plan) = dialog.plan().filter(|_| dialog.can_start()).cloned() else {
            return Task::none();
        };
        let (Some(left), Some(right)) = (self.tab_by_id(dialog.left), self.tab_by_id(dialog.right))
        else {
            self.dialog = None;
            return Task::none();
        };
        let site_limits = self.site_limits(&[left, right]);
        let (left, right) = (left.endpoint(), right.endpoint());
        self.dialog = None;
        self.compare.running = Some(RunningSync {
            tabs: [dialog.left, dialog.right],
            jobs: None,
            settled: 0,
            removed: HashMap::new(),
        });
        self.transfer_panel_open = true;
        self.notice = None;
        let queue = self.transfers.clone();
        Task::perform(
            async move {
                hoplix_core::execute_plan_with(&plan, &left, &right, &queue, &site_limits).await
            },
            |result| Message::Compare(CompareMessage::SyncStarted(result)),
        )
    }

    fn sync_started(&mut self, result: Result<Vec<JobId>, Error>) -> Task<Message> {
        match result {
            Ok(jobs) => {
                if let Some(running) = &mut self.compare.running {
                    running.jobs = Some(jobs);
                }
                self.sync_progressed()
            }
            Err(error) => {
                self.notice = Some(self.strings.format(
                    "sync.failed",
                    &[("detail", &ui::error_text(&self.strings, &error))],
                ));
                let tabs = self.compare.running.take().map(|running| running.tabs);
                self.refresh_tabs(tabs.unwrap_or_default())
            }
        }
    }

    pub(crate) fn sync_job_removed(&mut self, id: JobId, completed: bool) -> Task<Message> {
        let Some(running) = &mut self.compare.running else {
            return Task::none();
        };
        running.removed.insert(id, completed);
        self.sync_progressed()
    }

    pub(crate) fn sync_progressed(&mut self) -> Task<Message> {
        let Some(RunningSync {
            tabs,
            jobs: Some(jobs),
            settled,
            removed,
        }) = &self.compare.running
        else {
            return Task::none();
        };
        let finished = |id: &JobId| {
            removed.contains_key(id)
                || self
                    .transfer_job(*id)
                    .is_some_and(|job| job.status.is_finished())
        };
        // Jobs mostly finish in order, so only the jobs after the settled prefix need a look
        // until the last one is done; the full pass then catches jobs that were retried.
        let settled = settled
            + jobs[*settled..]
                .iter()
                .take_while(|id| finished(id))
                .count();
        let complete = settled == jobs.len() && jobs.iter().all(finished);
        let failed = complete
            && jobs.iter().any(|id| match removed.get(id) {
                Some(completed) => !completed,
                None => self
                    .transfer_job(*id)
                    .is_some_and(|job| job.status != hoplix_core::JobStatus::Completed),
            });
        let tabs = *tabs;
        if !complete {
            if let Some(running) = &mut self.compare.running {
                running.settled = settled;
            }
            return Task::none();
        }
        self.compare.running = None;
        self.notice = Some(
            self.strings
                .get(if failed {
                    "sync.done_failed"
                } else {
                    "sync.done"
                })
                .to_string(),
        );
        self.refresh_tabs(tabs)
    }

    pub fn sync_status(&self) -> Option<String> {
        let running = self.compare.running.as_ref()?;
        let Some(jobs) = running.jobs.as_ref().filter(|jobs| !jobs.is_empty()) else {
            return Some(self.strings.get("sync.running").to_string());
        };
        let done = jobs
            .iter()
            .filter(|id| {
                running.removed.contains_key(id)
                    || self
                        .transfer_job(**id)
                        .is_some_and(|job| job.status.is_finished())
            })
            .count();
        Some(self.strings.format(
            "sync.progress",
            &[
                ("done", &done.to_string()),
                ("total", &jobs.len().to_string()),
            ],
        ))
    }

    fn refresh_tabs(&mut self, tabs: [TabId; 2]) -> Task<Message> {
        Task::batch(tabs.into_iter().map(|tab| self.refresh(tab)))
    }

    // Lookup

    pub fn sync_dialog(&self) -> Option<&SyncDialog> {
        match &self.dialog {
            Some(Dialog::Sync(dialog)) => Some(dialog),
            _ => None,
        }
    }

    fn sync_dialog_mut(&mut self) -> Option<&mut SyncDialog> {
        match &mut self.dialog {
            Some(Dialog::Sync(dialog)) => Some(dialog),
            _ => None,
        }
    }

    pub fn visible_indices(&self, tab: &Tab) -> Option<Vec<usize>> {
        let comparison = self
            .compare
            .comparison
            .as_ref()
            .filter(|comparison| comparison.only_differences && comparison.involves(tab.id));
        if comparison.is_none() && !tab.is_filtered() {
            return None;
        }
        Some(
            tab.entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| {
                    tab.shows(entry)
                        && !comparison.is_some_and(|comparison| comparison.hides(tab.id, entry))
                })
                .map(|(index, _)| index)
                .collect(),
        )
    }
}

// Helpers

fn next_request() -> u64 {
    NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    use hoplix_core::{EntryKind, Side};

    use crate::app::LoadState;

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            name: name.to_string(),
            kind,
            size: Some(1),
            modified: None,
            is_link: false,
            permissions: None,
            owner: None,
        }
    }

    fn compared(path: &str, status: CompareStatus) -> ComparedEntry {
        ComparedEntry {
            path: path.to_string(),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            left: None,
            right: None,
            status,
        }
    }

    #[test]
    fn mirroring_to_targets_without_modification_times_skips_same_sizes() {
        let at =
            |seconds: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds);
        let file = |seconds: u64| Entry {
            modified: Some(at(seconds)),
            ..entry("a.txt", EntryKind::File)
        };
        let mut dialog = SyncDialog {
            left: 1,
            right: 2,
            left_title: "left".to_string(),
            right_title: "right".to_string(),
            direction: SyncDirection::LeftToRight,
            mode: SyncMode::Mirror,
            delete_extra: false,
            recursive: false,
            size_only: false,
            skip_hidden: false,
            exclude: String::new(),
            confirm_deletions: false,
            entries: Some(vec![ComparedEntry {
                left: Some(file(0)),
                right: Some(file(500)),
                ..compared("a.txt", CompareStatus::NewerRight)
            }]),
            error: None,
            left_keeps_modified: true,
            right_keeps_modified: true,
            recursive_entries: false,
            request: 0,
            plan: None,
        };
        dialog.replan();
        assert_eq!(dialog.plan().map(|plan| plan.actions.len()), Some(1));
        dialog.right_keeps_modified = false;
        dialog.replan();
        assert_eq!(dialog.options().targets_ignoring_modified(), [Side::Right]);
        assert_eq!(dialog.plan().map(|plan| plan.is_empty()), Some(true));
        dialog.direction = SyncDirection::Both;
        dialog.replan();
        assert_eq!(dialog.options().targets_ignoring_modified(), [Side::Right]);
        assert_eq!(dialog.plan().map(|plan| plan.is_empty()), Some(true));
        dialog.direction = SyncDirection::RightToLeft;
        assert!(dialog.options().targets_ignoring_modified().is_empty());
    }

    #[test]
    fn late_recursive_results_are_ignored_after_switching_back() {
        let mut app = Hoplix::with_settings(crate::settings::Settings::default(), None);
        for pane in 0..2 {
            app.panes.push(crate::app::Pane::default());
            let _ = app.open_local_tab(pane, None);
            let tab = &mut app.panes[pane].tabs[0];
            tab.path = format!("folder-{pane}");
            tab.state = LoadState::Ready;
        }
        let (left, right) = (app.panes[0].tabs[0].id, app.panes[1].tabs[0].id);
        let request = next_request();
        app.compare.comparison = Some(Comparison {
            request,
            ..Comparison::new(left, right, false, false)
        });
        let _ = app.recompare();
        let late = vec![compared("late.txt", CompareStatus::OnlyLeft)];
        let _ = app.update_compare(CompareMessage::Compared(request, Ok(late)));
        let comparison = app.compare.comparison.as_ref().expect("no comparison");
        assert!(!comparison.statuses.contains_key("late.txt"));
    }

    #[test]
    fn marks_follow_the_side_and_folders_collect_changes() {
        let mut comparison = Comparison::new(1, 2, true, true);
        comparison.apply(&[
            compared("docs", CompareStatus::Equal),
            compared("docs/a.txt", CompareStatus::NewerRight),
            compared("same", CompareStatus::Equal),
            compared("new.txt", CompareStatus::OnlyLeft),
            compared("old.txt", CompareStatus::NewerLeft),
        ]);
        let docs = entry("docs", EntryKind::Directory);
        let old = entry("old.txt", EntryKind::File);
        assert_eq!(comparison.mark(1, &docs), Some(Mark::ContentDiffers));
        assert_eq!(comparison.mark(1, &old), Some(Mark::NewerHere));
        assert_eq!(comparison.mark(2, &old), Some(Mark::OlderHere));
        assert_eq!(
            comparison.mark(1, &entry("new.txt", EntryKind::File)),
            Some(Mark::OnlyHere)
        );
        assert_eq!(comparison.mark(3, &old), None);
        let same = entry("same", EntryKind::Directory);
        assert!(comparison.hides(1, &same));
        comparison.recursive = false;
        assert!(!comparison.hides(1, &same));
        let counts = comparison.counts();
        assert_eq!(
            (
                counts.only_left,
                counts.newer_left,
                counts.different,
                counts.equal
            ),
            (1, 1, 1, 1)
        );
    }
}
