use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use hoplix_core::{
    ConflictPolicy, DEFAULT_WATCH_EXCLUDE, DEFAULT_WATCH_INTERVAL, Error, ErrorKind, JobId,
    JobOptions, JobStatus, Pattern, SiteLimit, Snapshot, SyncAction, SyncDirection, SyncEndpoint,
    SyncMode, SyncOptions, WatchChange, WatchOptions, Watcher, shown_name, watch_interval,
};
use iced::futures::channel::oneshot;
use iced::{Subscription, Task};

use crate::app::{Dialog, Hoplix, LoadState, Message, TabId};
use crate::settings::Layout;
use crate::transfers::{Direction, TransferTarget, same_file_system};
use crate::ui::{self, Choice};

// Constants

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchDialog {
    pub local: Option<TabId>,
    pub remote: Option<TabId>,
    pub local_choices: Vec<Choice<TabId>>,
    pub remote_choices: Vec<Choice<TabId>>,
    pub recursive: bool,
    pub interval: String,
    pub exclude: String,
    pub delete: bool,
    pub upload_differences: bool,
}

#[derive(Debug)]
pub struct FolderWatch {
    pub local_tab: TabId,
    pub remote_tab: TabId,
    pub local_title: String,
    pub remote_title: String,
    pub interval: Duration,
    pub uploaded: usize,
    pub failed: usize,
    root: PathBuf,
    local: SyncEndpoint,
    remote: SyncEndpoint,
    watcher: Option<Watcher>,
    options: WatchOptions,
    jobs: HashMap<JobId, String>,
    busy: bool,
    site_limits: Vec<SiteLimit>,
    generation: u64,
}

#[derive(Debug, Clone)]
pub struct Started {
    snapshot: Snapshot,
    folders: Vec<String>,
    jobs: Vec<(JobId, String)>,
}

#[derive(Debug, Clone)]
pub enum WatchMessage {
    Open(Option<TabId>),
    Local(TabId),
    Remote(TabId),
    Recursive(bool),
    Interval(String),
    Exclude(String),
    Delete(bool),
    UploadDifferences(bool),
    Started(u64, Result<Started, Error>),
    Poll,
    Scanned(u64, Result<Snapshot, Error>),
    Prepared(u64, Vec<WatchChange>, Vec<(String, Error)>),
    Stop,
}

// Dialog

impl WatchDialog {
    pub fn interval(&self) -> Option<Duration> {
        watch_interval(&self.interval)
    }

    pub fn can_start(&self) -> bool {
        self.local.is_some() && self.remote.is_some() && self.interval().is_some()
    }

    fn label(choices: &[Choice<TabId>], id: Option<TabId>) -> String {
        choices
            .iter()
            .find(|choice| Some(choice.value) == id)
            .map(|choice| choice.label.clone())
            .unwrap_or_default()
    }

    pub fn local_label(&self) -> String {
        Self::label(&self.local_choices, self.local)
    }

    pub fn remote_label(&self) -> String {
        Self::label(&self.remote_choices, self.remote)
    }
}

// Watch

impl FolderWatch {
    pub fn is_running(&self) -> bool {
        self.watcher.is_some()
    }

    pub fn involves(&self, tab: TabId) -> bool {
        self.local_tab == tab || self.remote_tab == tab
    }

    pub fn waiting(&self) -> usize {
        self.watcher.as_ref().map_or(0, Watcher::waiting) + self.jobs.len()
    }

    fn track(&mut self, job: JobId, path: String) -> TransferTarget {
        let directory = parent(&path)
            .and_then(|folder| self.remote.resolve(folder).ok())
            .unwrap_or_else(|| self.remote.path.clone());
        self.jobs.insert(job, path);
        TransferTarget {
            file_system: Arc::clone(&self.remote.file_system),
            directory,
            direction: Direction::Upload,
            site_limits: self.site_limits.clone(),
        }
    }
}

// Messages

impl Hoplix {
    pub(crate) fn update_watch(&mut self, message: WatchMessage) -> Task<Message> {
        match message {
            WatchMessage::Open(tab) => self.open_watch(tab),
            WatchMessage::Started(generation, result) => {
                return self.watch_started(generation, result);
            }
            WatchMessage::Poll => return self.poll_watch(),
            WatchMessage::Scanned(generation, result) => {
                return self.watch_scanned(generation, result);
            }
            WatchMessage::Prepared(generation, changes, failures) => {
                if let Some(watch) = self.watch_with(generation) {
                    watch.busy = false;
                    let task = self.refresh_changed(&changes, &failures);
                    self.queue_watch_changes(&changes, failures);
                    return task;
                }
            }
            WatchMessage::Stop => {
                if let Some(watch) = self.watch.take() {
                    self.notice = Some(
                        self.strings
                            .format("watch.stopped", &[("folder", &watch.local_title)]),
                    );
                }
            }
            message => self.edit_watch_dialog(message),
        }
        Task::none()
    }

    fn edit_watch_dialog(&mut self, message: WatchMessage) {
        let Some(Dialog::Watch(dialog)) = &mut self.dialog else {
            return;
        };
        match message {
            WatchMessage::Local(tab) => dialog.local = Some(tab),
            WatchMessage::Remote(tab) => dialog.remote = Some(tab),
            WatchMessage::Recursive(value) => dialog.recursive = value,
            WatchMessage::Interval(text) => dialog.interval = text,
            WatchMessage::Exclude(text) => dialog.exclude = text,
            WatchMessage::Delete(value) => dialog.delete = value,
            WatchMessage::UploadDifferences(value) => dialog.upload_differences = value,
            _ => {}
        }
    }

    // Opening

    fn open_watch(&mut self, tab: Option<TabId>) {
        let Some(origin) = tab
            .and_then(|id| self.tab_by_id(id))
            .or_else(|| self.focused_tab())
            .filter(|tab| tab.is_ready())
        else {
            self.notice = Some(self.strings.get("watch.need_tabs").to_string());
            return;
        };
        let origin_id = origin.id;
        let choices = |local: bool| -> Vec<Choice<TabId>> {
            self.panes
                .iter()
                .flat_map(|pane| pane.tabs.iter())
                .filter(|tab| tab.is_ready() && tab.is_local() == local)
                .map(|tab| Choice {
                    value: tab.id,
                    label: ui::tab_title(tab),
                })
                .collect()
        };
        let origin_is_local = origin.is_local();
        let fixed = vec![Choice {
            value: origin_id,
            label: ui::tab_title(origin),
        }];
        let others = choices(!origin_is_local);
        if others.is_empty() {
            self.notice = Some(self.strings.get("watch.need_tabs").to_string());
            return;
        }
        let partner = self
            .other_pane_tab(origin_id)
            .filter(|_| self.settings.layout == Layout::Classic)
            .filter(|id| others.iter().any(|choice| choice.value == *id))
            .or(match others.as_slice() {
                [only] => Some(only.value),
                _ => None,
            });
        let (local, remote, local_choices, remote_choices) = if origin_is_local {
            (Some(origin_id), partner, fixed, others)
        } else {
            (partner, Some(origin_id), others, fixed)
        };
        self.palette = None;
        self.menu = None;
        self.dialog = Some(Dialog::Watch(Box::new(WatchDialog {
            local,
            remote,
            local_choices,
            remote_choices,
            recursive: true,
            interval: DEFAULT_WATCH_INTERVAL.as_secs().to_string(),
            exclude: DEFAULT_WATCH_EXCLUDE.to_string(),
            delete: false,
            upload_differences: true,
        })));
    }

    // Starting

    pub(crate) fn start_watch(&mut self) -> Task<Message> {
        let Some(Dialog::Watch(dialog)) = self.dialog.clone() else {
            return Task::none();
        };
        let (Some(local_id), Some(remote_id), Some(interval)) =
            (dialog.local, dialog.remote, dialog.interval())
        else {
            return Task::none();
        };
        let (Some(local_tab), Some(remote_tab)) =
            (self.tab_by_id(local_id), self.tab_by_id(remote_id))
        else {
            self.dialog = None;
            return Task::none();
        };
        if same_file_system(&local_tab.file_system, &remote_tab.file_system)
            && local_tab.path == remote_tab.path
        {
            self.notice = Some(self.strings.get("transfer.same_folder").to_string());
            return Task::none();
        }
        let options = WatchOptions {
            recursive: dialog.recursive,
            delete: dialog.delete,
            exclude: Pattern::parse_list(&dialog.exclude),
            settle: self.services.watch_settle,
        };
        let local = local_tab.endpoint();
        let remote = remote_tab.endpoint();
        let root = PathBuf::from(&local_tab.path);
        let site_limits = self.site_limits(&[remote_tab]);
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        let watch = FolderWatch {
            local_tab: local_id,
            remote_tab: remote_id,
            local_title: ui::tab_title(local_tab),
            remote_title: ui::tab_title(remote_tab),
            interval,
            uploaded: 0,
            failed: 0,
            root: root.clone(),
            local: local.clone(),
            remote: remote.clone(),
            watcher: None,
            options: options.clone(),
            jobs: HashMap::new(),
            busy: true,
            site_limits: site_limits.clone(),
            generation,
        };
        self.notice = None;
        self.dialog = None;
        self.watch = Some(watch);
        let queue = self.transfers.clone();
        let upload_differences = dialog.upload_differences;
        Task::perform(
            async move {
                hoplix_core::prepare_target(&remote).await?;
                let snapshot = scan_in_background(root, options.clone()).await?;
                let mut folders = Vec::new();
                let mut jobs = Vec::new();
                if upload_differences {
                    let sync_options = SyncOptions {
                        compare: options.compare_options(),
                        direction: SyncDirection::LeftToRight,
                        mode: SyncMode::Update,
                        delete_extra: false,
                    };
                    let plan = hoplix_core::plan(&local, &remote, &sync_options).await?;
                    folders = plan
                        .actions
                        .iter()
                        .filter_map(|action| match action {
                            SyncAction::CreateDirectory { path, .. } => Some(path.clone()),
                            _ => None,
                        })
                        .collect();
                    let copies: Vec<String> = plan
                        .actions
                        .iter()
                        .filter_map(|action| match action {
                            SyncAction::Copy { path, .. } => Some(path.clone()),
                            _ => None,
                        })
                        .collect();
                    let ids = hoplix_core::execute_plan_with(
                        &plan,
                        &local,
                        &remote,
                        &queue,
                        &site_limits,
                    )
                    .await?;
                    jobs = ids.into_iter().zip(copies).collect();
                }
                Ok(Started {
                    snapshot,
                    folders,
                    jobs,
                })
            },
            move |result| Message::Watch(WatchMessage::Started(generation, result)),
        )
    }

    fn watch_started(&mut self, generation: u64, result: Result<Started, Error>) -> Task<Message> {
        let Some(watch) = self.watch_with(generation) else {
            return Task::none();
        };
        match result {
            Ok(started) => {
                watch.watcher = Some(Watcher::new(watch.options.clone(), &started.snapshot));
                watch.busy = false;
                let has_jobs = !started.jobs.is_empty();
                for (job, path) in started.jobs {
                    self.track_watch_job(job, path);
                }
                if has_jobs {
                    self.transfer_panel_open = true;
                }
                let finished: Vec<(JobId, JobStatus, bool)> = self
                    .transfer_jobs
                    .iter()
                    .filter(|job| job.status.is_finished())
                    .map(|job| (job.id, job.status.clone(), job.skipped > 0))
                    .collect();
                for (job, status, skipped) in finished {
                    self.finish_watch_transfer(job, &status, skipped);
                }
                let folders: Vec<&str> = started.folders.iter().map(String::as_str).collect();
                self.refresh_outdated(&folders, &[])
            }
            Err(error) => {
                self.watch = None;
                self.notice = Some(self.strings.format(
                    "watch.start_failed",
                    &[("detail", &ui::error_text(&self.strings, &error))],
                ));
                Task::none()
            }
        }
    }

    // Polling

    fn poll_watch(&mut self) -> Task<Message> {
        let Some(watch) = self
            .watch
            .as_mut()
            .filter(|watch| watch.is_running() && !watch.busy)
        else {
            return Task::none();
        };
        watch.busy = true;
        let generation = watch.generation;
        let (root, options) = (watch.root.clone(), watch.options.clone());
        Task::perform(scan_in_background(root, options), move |result| {
            Message::Watch(WatchMessage::Scanned(generation, result))
        })
    }

    fn watch_scanned(&mut self, generation: u64, result: Result<Snapshot, Error>) -> Task<Message> {
        let Some(watch) = self.watch_with(generation) else {
            return Task::none();
        };
        watch.busy = false;
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let folder = watch.local_title.clone();
                self.watch = None;
                self.notice = Some(self.strings.format(
                    "watch.stopped_local",
                    &[
                        ("folder", &folder),
                        ("detail", &ui::error_text(&self.strings, &error)),
                    ],
                ));
                return Task::none();
            }
        };
        let FolderWatch {
            watcher: Some(watcher),
            jobs,
            root,
            ..
        } = &mut *watch
        else {
            return Task::none();
        };
        let changes = watcher.poll(&snapshot, Instant::now(), |path| {
            !jobs.values().any(|busy| busy == path) && hoplix_core::can_read(root, path)
        });
        if changes
            .iter()
            .all(|change| change.is_upload() && !change.path().contains('/'))
        {
            self.queue_watch_changes(&changes, Vec::new());
            return Task::none();
        }
        watch.busy = true;
        let remote = watch.remote.clone();
        Task::perform(
            async move {
                let failures = hoplix_core::apply_structure(&changes, &remote).await;
                (changes, failures)
            },
            move |(changes, failures)| {
                Message::Watch(WatchMessage::Prepared(generation, changes, failures))
            },
        )
    }

    fn queue_watch_changes(&mut self, changes: &[WatchChange], failures: Vec<(String, Error)>) {
        for (path, error) in &failures {
            self.watch_failed(path, error);
        }
        let Some(watch) = &self.watch else {
            return;
        };
        let (local, remote, site_limits) = (
            watch.local.clone(),
            watch.remote.clone(),
            watch.site_limits.clone(),
        );
        for change in changes.iter().filter(|change| {
            change.is_upload() && !failures.iter().any(|(path, _)| path == change.path())
        }) {
            let path = change.path();
            match hoplix_core::upload_request(&local, &remote, path) {
                Ok(request) => {
                    let job = self.transfers.add_with(
                        request,
                        JobOptions {
                            policy: Some(ConflictPolicy::Overwrite),
                            keep_modified: true,
                            modified: None,
                            site_limits: site_limits.clone(),
                            case_folders: path.matches('/').count(),
                            ..JobOptions::default()
                        },
                    );
                    self.track_watch_job(job, path.to_string());
                }
                Err(error) => self.watch_failed(path, &error),
            }
        }
    }

    fn track_watch_job(&mut self, job: JobId, path: String) {
        if let Some(watch) = &mut self.watch {
            let target = watch.track(job, path);
            self.transfer_targets.insert(job, target);
        }
    }

    fn watch_failed(&mut self, path: &str, error: &Error) {
        if let Some(watch) = &mut self.watch {
            watch.failed += 1;
        }
        self.notice = Some(self.strings.format(
            "watch.item_failed",
            &[
                ("name", &shown_name(path)),
                ("detail", &ui::error_text(&self.strings, error)),
            ],
        ));
    }

    pub(crate) fn finish_watch_transfer(&mut self, job: JobId, status: &JobStatus, skipped: bool) {
        let Some(path) = self
            .watch
            .as_mut()
            .and_then(|watch| watch.jobs.remove(&job))
        else {
            return;
        };
        match status {
            // Skipped when the server has the name in another spelling and the user kept it.
            JobStatus::Completed if skipped => {}
            JobStatus::Completed => {
                if let Some(watch) = &mut self.watch {
                    watch.uploaded += 1;
                }
            }
            JobStatus::Failed(error) => self.watch_failed(&path, error),
            // Only the user cancels a job, in the queue, so this is neither an error nor news.
            _ => {}
        }
    }

    // Refreshing

    fn refresh_changed(
        &mut self,
        changes: &[WatchChange],
        failures: &[(String, Error)],
    ) -> Task<Message> {
        let mut created = Vec::new();
        let mut deleted = Vec::new();
        for change in changes
            .iter()
            .filter(|change| !failures.iter().any(|(path, _)| path == change.path()))
        {
            match change {
                WatchChange::CreateDirectory(path) => created.push(path.as_str()),
                WatchChange::Upload { path, .. } => created.extend(parent(path)),
                WatchChange::Delete { path, .. } => deleted.push(path.as_str()),
            }
        }
        self.refresh_outdated(&created, &deleted)
    }

    fn refresh_outdated(&mut self, created: &[&str], deleted: &[&str]) -> Task<Message> {
        let Some(watch) = &self.watch else {
            return Task::none();
        };
        let remote = &watch.remote;
        let created = created
            .iter()
            .flat_map(|path| std::iter::successors(Some(*path), |path| parent(path)))
            .map(|path| (path, true));
        let deleted = deleted.iter().map(|path| (*path, false));
        let expected: Vec<(String, &str, bool)> = created
            .chain(deleted)
            .filter_map(|(path, present)| {
                let directory = remote.resolve(parent(path).unwrap_or_default()).ok()?;
                let name = path.rsplit('/').next()?;
                Some((directory, name, present))
            })
            .collect();
        let outdated: Vec<TabId> = self
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .filter(|tab| same_file_system(&tab.file_system, &remote.file_system))
            .filter(|tab| {
                expected.iter().any(|(directory, name, present)| {
                    tab.path == *directory
                        && tab.entries.iter().any(|entry| entry.name == *name) != *present
                })
            })
            .map(|tab| tab.id)
            .collect();
        Task::batch(outdated.into_iter().map(|tab| self.refresh(tab)))
    }

    // Stopping

    pub(crate) fn check_watch(&mut self) {
        let Some(watch) = &self.watch else {
            return;
        };
        let key = match self.tab_by_id(watch.remote_tab) {
            None => Some("watch.stopped_closed"),
            Some(tab) if !same_file_system(&tab.file_system, &watch.remote.file_system) => {
                Some("watch.stopped_disconnected")
            }
            Some(tab) => match &tab.state {
                LoadState::Disconnected => Some("watch.stopped_disconnected"),
                LoadState::Failed(error) if error.kind() == ErrorKind::ConnectionFailed => {
                    Some("watch.stopped_disconnected")
                }
                _ => None,
            },
        };
        if let Some(key) = key {
            let folder = watch.remote_title.clone();
            self.watch = None;
            self.notice = Some(self.strings.format(key, &[("folder", &folder)]));
        }
    }

    fn watch_with(&mut self, generation: u64) -> Option<&mut FolderWatch> {
        self.watch
            .as_mut()
            .filter(|watch| watch.generation == generation)
    }
}

// Helpers

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder)
}

async fn scan_in_background(root: PathBuf, options: WatchOptions) -> Result<Snapshot, Error> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let result = hoplix_core::scan(&root, &options)
            .map_err(|error| Error::from_io(&error, &root.to_string_lossy()));
        let _ = sender.send(result);
    });
    receiver
        .await
        .unwrap_or_else(|_| Err(Error::new(ErrorKind::Other, "")))
}

// Subscriptions

pub fn subscription(app: &Hoplix) -> Subscription<Message> {
    match &app.watch {
        Some(watch) if watch.is_running() => {
            iced::time::every(watch.interval).map(|_| Message::Watch(WatchMessage::Poll))
        }
        _ => Subscription::none(),
    }
}
