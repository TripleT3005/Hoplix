use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Component, Path};
use std::sync::Arc;

use hoplix_core::{
    Conflict, ConflictDecision, ConflictPolicy, ExistingName, FileSystem, JobId, JobOptions,
    JobSnapshot, JobStatus, SiteLimit, TransferEvent, TransferQueue, TransferRequest, shown_name,
};
use iced::futures::SinkExt;
use iced::keyboard::Modifiers;
use iced::{Point, Subscription, Task, event, keyboard, mouse};

use crate::app::{Dialog, Hoplix, Message, Tab, TabId};
use crate::queue_store::Endpoints;
use crate::session::TabOrigin;

// Constants

const DRAG_THRESHOLD: f32 = 6.0;
const EVENT_BUFFER: usize = 256;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    Pane(usize),
    Tab(TabId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drag {
    pub source: TabId,
    pub moved: bool,
    origin: Option<Point>,
    collapse: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferAction {
    Pause(JobId),
    Resume(JobId),
    Cancel(JobId),
    Retry(JobId),
    Remove(JobId),
    Connect(JobId),
    PauseAll,
    ResumeAll,
    CancelAll,
    ClearFinished,
    TogglePanel,
    PolicySelected(ConflictPolicy),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Download,
    Upload,
    Copy,
}

impl Direction {
    pub(crate) fn between(source: &Tab, target: &Tab) -> Self {
        match (
            source.file_system.is_remote(),
            target.file_system.is_remote(),
        ) {
            (true, false) => Self::Download,
            (false, true) => Self::Upload,
            _ => Self::Copy,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransferTarget {
    pub file_system: Arc<dyn FileSystem>,
    pub directory: String,
    pub direction: Direction,
    pub site_limits: Vec<SiteLimit>,
}

impl Drag {
    pub fn new(source: TabId, collapse: Option<usize>) -> Self {
        Self {
            source,
            moved: false,
            origin: None,
            collapse,
        }
    }
}

// Selection

pub(crate) fn select(tab: &mut Tab, index: usize, modifiers: Modifiers) -> Option<usize> {
    if modifiers.shift() {
        let anchor = tab.anchor.unwrap_or(index);
        tab.selection = (anchor.min(index)..=anchor.max(index)).collect();
        tab.anchor = Some(anchor);
        return None;
    }
    if modifiers.command() {
        if let Some(position) = tab.selection.iter().position(|&item| item == index) {
            tab.selection.remove(position);
        } else {
            tab.selection.push(index);
            tab.selection.sort_unstable();
        }
        tab.anchor = Some(index);
        return None;
    }
    if tab.is_selected(index) && tab.selection.len() > 1 {
        return Some(index);
    }
    tab.selection = vec![index];
    tab.anchor = Some(index);
    None
}

// Messages

impl Hoplix {
    pub(crate) fn update_transfers(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TransferEvent(event) => return self.apply_transfer_event(event),
            Message::Transfer(action) => return self.run_transfer_action(action),
            Message::TransferTo { from, to } => return self.start_transfers(from, to),
            Message::ConflictAnswered(decision) => return self.answer_conflict(decision),
            Message::ConflictApplyToAll(value) => {
                if let Some(Dialog::Conflict { apply_to_all, .. }) = &mut self.dialog {
                    *apply_to_all = value;
                }
            }
            Message::ModifiersChanged(modifiers) => self.modifiers = modifiers,
            Message::DragEntered(target) => self.drop_target = Some(target),
            Message::DragLeft(left, fallback) => {
                if self.drop_target == Some(left) {
                    self.drop_target = fallback;
                }
            }
            Message::CursorMoved(position) => {
                if let Some(drag) = &mut self.drag {
                    match drag.origin {
                        None => drag.origin = Some(position),
                        Some(origin) if origin.distance(position) > DRAG_THRESHOLD => {
                            drag.moved = true;
                        }
                        Some(_) => {}
                    }
                }
            }
            Message::MouseReleased => return self.finish_drag(),
            _ => {}
        }
        Task::none()
    }

    fn apply_transfer_event(&mut self, event: TransferEvent) -> Task<Message> {
        match event {
            TransferEvent::Updated(snapshot) => {
                let id = snapshot.id;
                let status = snapshot.status.clone();
                let skipped = snapshot.skipped > 0;
                let finished = status.is_finished();
                let position = self.transfer_jobs.binary_search_by_key(&id, |job| job.id);
                let was_finished =
                    position.is_ok_and(|index| self.transfer_jobs[index].status.is_finished());
                if finished && !was_finished {
                    self.record_finished(&snapshot);
                }
                match position {
                    Ok(index) => self.transfer_jobs[index] = snapshot,
                    Err(index) => self.transfer_jobs.insert(index, snapshot),
                }
                self.persist(false);
                if finished && !was_finished {
                    self.finish_watch_transfer(id, &status, skipped);
                    return Task::batch([
                        self.refresh_target(id),
                        self.finish_edit_transfer(id, &status),
                        self.sync_progressed(),
                    ]);
                }
            }
            TransferEvent::Removed(id) => {
                let mut completed = false;
                if let Ok(index) = self.transfer_jobs.binary_search_by_key(&id, |job| job.id) {
                    completed = self.transfer_jobs.remove(index).status == JobStatus::Completed;
                }
                self.transfer_targets.remove(&id);
                self.forget_job(id);
                self.persist(false);
                return self.sync_job_removed(id, completed);
            }
            TransferEvent::Conflict(conflict) => {
                self.conflicts.push_back(conflict);
                self.show_next_conflict();
            }
            TransferEvent::Verified { .. } => {}
        }
        Task::none()
    }

    fn run_transfer_action(&mut self, action: TransferAction) -> Task<Message> {
        let queue = &self.transfers;
        match action {
            TransferAction::Pause(id) => queue.pause(id),
            TransferAction::Resume(id) if self.is_waiting(id) => return self.connect_waiting(id),
            TransferAction::Resume(id) => queue.resume(id),
            TransferAction::Connect(id) => return self.connect_waiting(id),
            TransferAction::Cancel(id) => queue.cancel(id),
            TransferAction::Retry(id) => queue.retry(id),
            TransferAction::Remove(id) => queue.remove(id),
            TransferAction::PauseAll => queue.pause_all(),
            TransferAction::ResumeAll => {
                for job in &self.transfer_jobs {
                    if !self.store.waiting.contains_key(&job.id) {
                        queue.resume(job.id);
                    }
                }
            }
            TransferAction::CancelAll => queue.cancel_all(),
            TransferAction::ClearFinished => queue.clear_finished(),
            TransferAction::TogglePanel => self.transfer_panel_open = !self.transfer_panel_open,
            TransferAction::PolicySelected(policy) => queue.set_policy(policy),
        }
        Task::none()
    }

    // Starting

    pub(crate) fn start_transfers(&mut self, from: TabId, to: TabId) -> Task<Message> {
        if from == to {
            return Task::none();
        }
        let Some(source) = self.tab_by_id(from) else {
            return Task::none();
        };
        let Some(target) = self.tab_by_id(to) else {
            return Task::none();
        };
        if source.path.is_empty() || target.path.is_empty() {
            return Task::none();
        }
        if !target.is_open() {
            self.notice = Some(self.strings.get("transfer.not_connected").to_string());
            return Task::none();
        }
        let mut sources = source.transfer_sources();
        if sources.is_empty() {
            return Task::none();
        }
        if same_server(&source.file_system, &target.file_system) {
            let file_system = source.file_system.as_ref();
            sources.retain(|path| {
                !file_system
                    .parent(path)
                    .is_some_and(|parent| same_folder_on(file_system, &parent, &target.path))
            });
            if sources.is_empty() {
                self.notice = Some(self.strings.get("transfer.same_folder").to_string());
                return Task::none();
            }
        }
        let direction = Direction::between(source, target);
        let site_limits = self.site_limits(&[source, target]);
        let endpoints = self
            .location_of(source)
            .zip(self.location_of(target))
            .map(|(source, target)| Endpoints { source, target });
        let source_file_system = Arc::clone(&source.file_system);
        let target_file_system = Arc::clone(&target.file_system);
        let target_path = target.path.clone();
        for source_path in sources {
            self.queue_transfer(
                Arc::clone(&source_file_system),
                source_path,
                TransferTarget {
                    file_system: Arc::clone(&target_file_system),
                    directory: target_path.clone(),
                    direction,
                    site_limits: site_limits.clone(),
                },
                endpoints.clone(),
            );
        }
        self.notice = None;
        self.transfer_panel_open = true;
        Task::none()
    }

    pub(crate) fn queue_transfer(
        &mut self,
        source: Arc<dyn FileSystem>,
        source_path: String,
        target: TransferTarget,
        endpoints: Option<Endpoints>,
    ) -> JobId {
        let request = TransferRequest {
            source,
            source_path,
            target: Arc::clone(&target.file_system),
            target_directory: target.directory.clone(),
            target_name: None,
        };
        let id = self.transfers.add_with(
            request,
            JobOptions {
                keep_modified: true,
                site_limits: target.site_limits.clone(),
                ..JobOptions::default()
            },
        );
        self.remember_endpoints(id, endpoints);
        self.transfer_targets.insert(id, target);
        id
    }

    pub(crate) fn site_limits(&self, tabs: &[&Tab]) -> Vec<SiteLimit> {
        let mut limits: Vec<SiteLimit> = Vec::new();
        for tab in tabs {
            let TabOrigin::Site(id) = &tab.origin else {
                continue;
            };
            if let Some(site) = self.sites.get(id)
                && let Some(max) = site.max_transfers
                && !limits.iter().any(|limit| limit.site == site.id)
            {
                limits.push(SiteLimit::new(&site.id, max));
            }
        }
        limits
    }

    // Jobs are kept sorted by id, so lookups can use a binary search.
    pub(crate) fn transfer_job(&self, id: JobId) -> Option<&JobSnapshot> {
        self.transfer_jobs
            .binary_search_by_key(&id, |job| job.id)
            .ok()
            .map(|index| &self.transfer_jobs[index])
    }

    pub fn held_by_site_limit(&self, job: JobId) -> Option<usize> {
        let limits = &self.transfer_targets.get(&job)?.site_limits;
        if limits.is_empty() {
            return None;
        }
        let position = self
            .transfer_jobs
            .binary_search_by_key(&job, |other| other.id)
            .ok()?;
        limits
            .iter()
            .find(|limit| {
                let ahead = self
                    .transfer_jobs
                    .iter()
                    .enumerate()
                    .filter(|(index, other)| {
                        other.status.is_active()
                            || (*index < position && other.status == JobStatus::Queued)
                    })
                    .filter(|(_, other)| other.id != job)
                    .filter_map(|(_, other)| self.transfer_targets.get(&other.id))
                    .filter(|other| other.site_limits.iter().any(|item| item.site == limit.site))
                    .count();
                ahead >= limit.max
            })
            .map(|limit| limit.max)
    }

    pub(crate) fn other_pane_tab(&self, id: TabId) -> Option<TabId> {
        let (pane, _) = self.locate(id)?;
        self.panes
            .iter()
            .enumerate()
            .find(|(index, _)| *index != pane)
            .and_then(|(_, other)| other.active_tab())
            .map(|tab| tab.id)
    }

    pub(crate) fn other_side_target(&self, id: TabId) -> Option<TabId> {
        self.other_pane_tab(id)
            .filter(|other| self.tab_by_id(*other).is_some_and(Tab::is_open))
    }

    pub fn transfer_destinations(&self, id: TabId) -> Vec<(TabId, String)> {
        let current = self.tab_by_id(id).filter(|tab| tab.search.is_none());
        self.other_tabs(id, |tab| {
            current.is_none_or(|current| !same_place(current, tab))
        })
    }

    pub fn comparison_partners(&self, id: TabId) -> Vec<(TabId, String)> {
        self.other_tabs(id, |_| true)
    }

    fn other_tabs(&self, id: TabId, keep: impl Fn(&Tab) -> bool) -> Vec<(TabId, String)> {
        let mut targets: Vec<&Tab> = Vec::new();
        for tab in self.panes.iter().flat_map(|pane| pane.tabs.iter()) {
            let listed = targets.iter().any(|other| same_location(other, tab));
            if tab.id != id && tab.is_open() && !listed && keep(tab) {
                targets.push(tab);
            }
        }
        let mut destinations: Vec<(TabId, String)> = Vec::with_capacity(targets.len());
        let mut used: HashMap<String, usize> = HashMap::new();
        for tab in &targets {
            let title = crate::ui::tab_title(tab);
            let ambiguous = targets
                .iter()
                .any(|other| other.path != tab.path && crate::ui::tab_title(other) == title);
            let label = if ambiguous {
                format!("{title} ({})", shown_name(&tab.path))
            } else {
                title
            };
            let count = used.entry(label.clone()).or_default();
            *count += 1;
            let label = if *count > 1 {
                format!("{label} ({count})")
            } else {
                label
            };
            destinations.push((tab.id, label));
        }
        destinations
    }

    // Dragging

    fn finish_drag(&mut self) -> Task<Message> {
        let Some(drag) = self.drag.take() else {
            return Task::none();
        };
        if !drag.moved {
            if let Some(index) = drag.collapse
                && let Some(tab) = self.tab_mut(drag.source)
            {
                tab.selection = vec![index];
                tab.anchor = Some(index);
            }
            return Task::none();
        }
        let target = match self.drop_target {
            Some(DropTarget::Tab(id)) => Some(id),
            Some(DropTarget::Pane(pane)) => self
                .panes
                .get(pane)
                .and_then(|pane| pane.active_tab())
                .map(|tab| tab.id),
            None => None,
        };
        match target {
            Some(target) if target != drag.source => self.start_transfers(drag.source, target),
            _ => Task::none(),
        }
    }

    // Conflicts

    pub(crate) fn answer_conflict(&mut self, decision: ConflictDecision) -> Task<Message> {
        let Some(Dialog::Conflict {
            conflict,
            apply_to_all,
        }) = self.dialog.take()
        else {
            return Task::none();
        };
        self.forget_conflict(conflict.job);
        self.transfers.decide(conflict.job, decision, apply_to_all);
        if apply_to_all {
            // An answer for all covers the waiting conflicts of its own kind only: one about
            // upper and lower case those of the same run, any other one the other conflicts.
            // Resuming continues a file of the same name, so a file under another name still
            // asks, as the core does for an answer it remembers.
            let transfers = &self.transfers;
            let case = conflict.existing_name.is_some();
            self.conflicts.retain(|waiting| {
                let covered = if case {
                    let differs_in_case =
                        matches!(waiting.existing_name, Some(ExistingName::DiffersInCase(_)));
                    waiting.existing_name.is_some()
                        && waiting.run == conflict.run
                        && !(decision == ConflictDecision::Resume && differs_in_case)
                } else {
                    waiting.existing_name.is_none()
                };
                if covered {
                    transfers.decide(waiting.job, decision, false);
                }
                !covered
            });
        }
        self.show_next_conflict();
        Task::none()
    }

    // A shown conflict stays in the queue until it is answered, so it comes back if another
    // dialog takes its place.
    pub(crate) fn show_next_conflict(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        while let Some(conflict) = self.conflicts.front() {
            let waiting = self
                .transfer_job(conflict.job)
                .is_some_and(|job| job.status == JobStatus::WaitingForDecision);
            if waiting {
                self.dialog = Some(Dialog::Conflict {
                    conflict: conflict.clone(),
                    apply_to_all: false,
                });
                return;
            }
            self.conflicts.pop_front();
        }
    }

    pub(crate) fn forget_conflict(&mut self, job: JobId) {
        self.conflicts.retain(|waiting| waiting.job != job);
    }

    // Refreshing

    fn refresh_target(&mut self, id: JobId) -> Task<Message> {
        let Some(target) = self.transfer_targets.get(&id).cloned() else {
            return Task::none();
        };
        let tabs: Vec<TabId> = self
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .filter(|tab| {
                tab.path == target.directory
                    && same_file_system(&tab.file_system, &target.file_system)
            })
            .map(|tab| tab.id)
            .collect();
        Task::batch(tabs.into_iter().map(|tab| self.relist(tab)))
    }
}

// Helpers

// Replacing a file under another name loses that file, so Enter skips it instead.
pub(crate) fn default_decision(conflict: &Conflict) -> ConflictDecision {
    match conflict.existing_name {
        Some(ExistingName::DiffersInCase(_)) => ConflictDecision::Skip,
        _ => ConflictDecision::Overwrite,
    }
}

pub(crate) fn same_file_system(a: &Arc<dyn FileSystem>, b: &Arc<dyn FileSystem>) -> bool {
    (!a.is_remote() && !b.is_remote()) || std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

pub(crate) fn same_location(a: &Tab, b: &Tab) -> bool {
    a.path == b.path && same_file_system(&a.file_system, &b.file_system)
}

// Two connections to the same server reach the same files, although each is a file system of
// its own.
pub(crate) fn same_server(a: &Arc<dyn FileSystem>, b: &Arc<dyn FileSystem>) -> bool {
    same_file_system(a, b)
        || (a.is_remote() && b.is_remote() && a.url("/").is_some_and(|url| b.url("/") == Some(url)))
}

// The same folder, also through another connection to the same server or written differently.
pub(crate) fn same_place(a: &Tab, b: &Tab) -> bool {
    same_server(&a.file_system, &b.file_system)
        && same_folder_on(a.file_system.as_ref(), &a.path, &b.path)
}

// A typed path may end in a separator, and on Windows it may use `/` or another case.
pub(crate) fn same_folder_on(file_system: &dyn FileSystem, a: &str, b: &str) -> bool {
    if file_system.is_remote() {
        server_folder(a) == server_folder(b)
    } else {
        local_parts(a) == local_parts(b)
    }
}

fn server_folder(path: &str) -> &str {
    match path.trim().trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    }
}

fn local_parts(path: &str) -> Vec<String> {
    let fold = |text: &OsStr| {
        let text = text.to_string_lossy();
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text.into_owned()
        }
    };
    Path::new(path.trim())
        .components()
        .map(|part| match part {
            Component::Normal(name) => fold(name),
            Component::Prefix(prefix) => fold(prefix.as_os_str()),
            other => other.as_os_str().to_string_lossy().into_owned(),
        })
        .collect()
}

// Subscriptions

pub fn subscription(app: &Hoplix) -> Subscription<Message> {
    let mut subscriptions = vec![
        Subscription::run_with(app.transfers.clone(), transfer_events),
        event::listen_with(input_event),
        iced::window::events().map(|(id, event)| Message::Window(id, event)),
    ];
    if app.drag.is_some() {
        subscriptions.push(event::listen_with(cursor_event));
    }
    Subscription::batch(subscriptions)
}

fn transfer_events(queue: &TransferQueue) -> impl iced::futures::Stream<Item = Message> + use<> {
    let queue = queue.clone();
    iced::stream::channel(EVENT_BUFFER, async move |mut output| {
        let mut events = queue.subscribe();
        let forward = async move {
            while let Some(event) = events.recv().await {
                if output.send(Message::TransferEvent(event)).await.is_err() {
                    break;
                }
            }
        };
        let driver = queue.drive();
        iced::futures::future::select(Box::pin(driver), Box::pin(forward)).await;
    })
}

pub(crate) fn input_event(
    event: iced::Event,
    status: event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            Some(Message::ModifiersChanged(modifiers))
        }
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            Some(Message::KeyPressed {
                key,
                modifiers,
                captured: status == event::Status::Captured,
            })
        }
        _ => None,
    }
}

pub(crate) fn cursor_event(
    event: iced::Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(Message::CursorMoved(position))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{LoadState, Pane};
    use crate::settings::{Layout, Settings};
    use hoplix_core::{Conflict, Entry, EntryKind, ExistingName, LocalFileSystem};

    fn app(layout: Layout) -> Hoplix {
        let settings = Settings {
            layout,
            ..Settings::default()
        };
        let mut app = Hoplix::with_settings(settings, None);
        for _ in 0..layout.pane_count() {
            app.panes.push(Pane::default());
            let _ = app.open_local_tab(app.panes.len() - 1, None);
        }
        for (index, tab) in app
            .panes
            .iter_mut()
            .flat_map(|pane| pane.tabs.iter_mut())
            .enumerate()
        {
            tab.path = format!("/folder{index}");
            tab.entries = ["a", "b", "c", "d"]
                .iter()
                .map(|name| Entry {
                    name: (*name).to_string(),
                    kind: EntryKind::File,
                    size: Some(1),
                    modified: None,
                    is_link: false,
                    permissions: None,
                    owner: None,
                })
                .collect();
        }
        app
    }

    fn press(app: &mut Hoplix, index: usize, modifiers: Modifiers) {
        app.modifiers = modifiers;
        let _ = app.update(Message::Tab(1, crate::app::TabMessage::Select(index)));
    }

    // Selection

    #[test]
    fn clicks_select_toggle_and_extend() {
        let mut app = app(Layout::Modern);
        press(&mut app, 1, Modifiers::default());
        assert_eq!(app.panes[0].tabs[0].selection, [1]);
        press(&mut app, 3, Modifiers::SHIFT);
        assert_eq!(app.panes[0].tabs[0].selection, [1, 2, 3]);
        press(&mut app, 2, Modifiers::CTRL);
        assert_eq!(app.panes[0].tabs[0].selection, [1, 3]);
        press(&mut app, 0, Modifiers::CTRL);
        assert_eq!(app.panes[0].tabs[0].selection, [0, 1, 3]);

        press(&mut app, 1, Modifiers::default());
        assert_eq!(app.panes[0].tabs[0].selection, [0, 1, 3]);
        let _ = app.update(Message::MouseReleased);
        assert_eq!(app.panes[0].tabs[0].selection, [1]);
        assert!(app.drag.is_none());
    }

    // Transfers

    #[test]
    fn dragging_onto_the_other_pane_queues_transfers() {
        let mut app = app(Layout::Classic);
        press(&mut app, 0, Modifiers::default());
        press(&mut app, 2, Modifiers::CTRL);
        let _ = app.update(Message::CursorMoved(Point::new(10.0, 10.0)));
        let _ = app.update(Message::CursorMoved(Point::new(80.0, 12.0)));
        let _ = app.update(Message::DragEntered(DropTarget::Pane(1)));
        let _ = app.update(Message::MouseReleased);

        let jobs = app.transfers.snapshots();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].name, "a");
        assert_eq!(jobs[1].name, "c");
        assert!(app.transfer_panel_open);
        let target = app
            .transfer_targets
            .get(&jobs[0].id)
            .expect("target missing");
        assert_eq!(target.directory, "/folder1");
        assert_eq!(target.direction, Direction::Copy);
    }

    #[test]
    fn short_clicks_and_same_folders_do_not_transfer() {
        let mut app = app(Layout::Classic);
        press(&mut app, 0, Modifiers::default());
        let _ = app.update(Message::CursorMoved(Point::new(10.0, 10.0)));
        let _ = app.update(Message::CursorMoved(Point::new(12.0, 11.0)));
        let _ = app.update(Message::DragEntered(DropTarget::Pane(1)));
        let _ = app.update(Message::MouseReleased);
        assert!(app.transfers.snapshots().is_empty());

        app.panes[1].tabs[0].path = "/folder0".to_string();
        let _ = app.update(Message::Tab(1, crate::app::TabMessage::CopyToOtherPane));
        assert!(app.transfers.snapshots().is_empty());
        assert!(app.notice.is_some());

        app.panes[1].tabs[0].path = "/elsewhere".to_string();
        let _ = app.update(Message::TransferTo { from: 1, to: 2 });
        assert_eq!(app.transfers.snapshots().len(), 1);
    }

    #[test]
    fn the_same_folder_written_differently_is_no_target() {
        let mut app = app(Layout::Classic);
        press(&mut app, 0, Modifiers::default());
        let mut spellings = vec!["/folder0/", "/folder0//"];
        if cfg!(windows) {
            spellings.extend([r"\folder0", r"\FOLDER0\"]);
        }
        for path in spellings {
            app.notice = None;
            app.panes[1].tabs[0].path = path.to_string();
            let _ = app.update(Message::Tab(1, crate::app::TabMessage::CopyToOtherPane));
            assert!(app.transfers.snapshots().is_empty(), "{path}");
            assert_eq!(
                app.notice.as_deref(),
                Some(app.strings.get("transfer.same_folder")),
                "{path}"
            );
            assert!(app.transfer_destinations(1).is_empty(), "{path}");
        }
    }

    #[test]
    fn folders_compare_by_their_parts() {
        let local = LocalFileSystem;
        assert!(same_folder_on(&local, "/srv/data/", "/srv/data"));
        assert!(!same_folder_on(&local, "/srv/data", "/srv/data2"));
        assert_eq!(
            same_folder_on(&local, r"C:\Data\", "c:/data"),
            cfg!(windows)
        );
        let server = crate::session::Offline::shared("Server");
        assert!(same_folder_on(server.as_ref(), "/var/www/", "/var/www"));
        assert!(same_folder_on(server.as_ref(), "/", "//"));
        assert!(!same_folder_on(server.as_ref(), "/var/WWW", "/var/www"));
        assert!(!same_folder_on(server.as_ref(), r"/var/www\", "/var/www"));
    }

    #[test]
    fn destinations_list_other_tabs() {
        let mut app = app(Layout::Modern);
        let _ = app.open_tab(
            0,
            Arc::new(LocalFileSystem),
            Some("Server".to_string()),
            None,
        );
        app.panes[0].tabs[1].path = "/srv".to_string();
        let destinations = app.transfer_destinations(1);
        assert_eq!(destinations, [(2, "Server: srv".to_string())]);
    }

    #[test]
    fn destinations_leave_out_copies_and_tell_equal_names_apart() {
        let mut app = app(Layout::Modern);
        for path in ["/one/web", "/one/web", "/two/web", "/docs"] {
            let _ = app.open_local_tab(0, None);
            app.panes[0].tabs.last_mut().expect("no tab").path = path.to_string();
        }
        assert_eq!(
            app.transfer_destinations(1),
            [
                (2, "web (/one/web)".to_string()),
                (4, "web (/two/web)".to_string()),
                (5, "docs".to_string()),
            ]
        );
    }

    #[test]
    fn the_current_folder_is_no_copy_target_but_can_be_compared() {
        let mut app = app(Layout::Modern);
        for path in ["/folder0", "/docs"] {
            let _ = app.open_local_tab(0, None);
            app.panes[0].tabs.last_mut().expect("no tab").path = path.to_string();
        }
        assert_eq!(app.transfer_destinations(1), [(3, "docs".to_string())]);
        assert_eq!(
            app.comparison_partners(1),
            [(2, "folder0".to_string()), (3, "docs".to_string())]
        );
        assert_eq!(app.transfer_destinations(3), [(1, "folder0".to_string())]);
    }

    #[test]
    fn separate_connections_to_the_same_folder_are_numbered() {
        let mut app = app(Layout::Modern);
        for _ in 0..2 {
            let _ = app.open_tab(
                0,
                crate::session::Offline::shared("Server"),
                Some("Server".to_string()),
                None,
            );
            app.panes[0].tabs.last_mut().expect("no tab").path = "/srv".to_string();
        }
        assert_eq!(
            app.transfer_destinations(1),
            [
                (2, "Server: srv".to_string()),
                (3, "Server: srv (2)".to_string()),
            ]
        );
    }

    #[test]
    fn disconnected_tabs_are_no_target() {
        let mut app = app(Layout::Classic);
        press(&mut app, 0, Modifiers::default());
        app.panes[1].tabs[0].state = LoadState::Disconnected;
        assert!(app.transfer_destinations(1).is_empty());
        assert_eq!(app.other_side_target(1), None);
        let _ = app.update(Message::TransferTo { from: 1, to: 2 });
        assert!(app.transfers.snapshots().is_empty());
        assert_eq!(
            app.notice.as_deref(),
            Some(app.strings.get("transfer.not_connected"))
        );
        let _ = app.update(Message::Connected(Ok(crate::session::Offline::shared(
            "Server",
        ))));
        assert_eq!(app.notice, None);
    }

    // Conflicts

    fn wait_for_decisions(app: &mut Hoplix, conflicts: &[(JobId, Option<ExistingName>, JobId)]) {
        for (id, existing_name, run) in conflicts {
            app.transfer_jobs.push(hoplix_core::JobSnapshot {
                id: *id,
                name: "x".to_string(),
                source_path: "x".to_string(),
                target_path: "y".to_string(),
                is_directory: false,
                status: JobStatus::WaitingForDecision,
                transferred: 0,
                existing_bytes: 0,
                total: Some(1),
                files_done: 0,
                files_total: Some(1),
                skipped: 0,
                rejected: Vec::new(),
                bytes_per_second: 0.0,
                current_file: None,
                checksum: None,
                elapsed: std::time::Duration::ZERO,
            });
            let _ = app.update(Message::TransferEvent(TransferEvent::Conflict(Conflict {
                job: *id,
                target_path: format!("/t/{id}"),
                source_size: 2,
                target_size: 1,
                can_resume: true,
                existing_name: existing_name.clone(),
                run: *run,
            })));
        }
    }

    fn shown_conflict(app: &Hoplix) -> Option<JobId> {
        match &app.dialog {
            Some(Dialog::Conflict { conflict, .. }) => Some(conflict.job),
            _ => None,
        }
    }

    #[test]
    fn conflicts_show_one_after_another() {
        let mut app = app(Layout::Modern);
        wait_for_decisions(&mut app, &[(1, None, 1), (2, None, 2)]);
        assert_eq!(shown_conflict(&app), Some(1));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Skip));
        assert_eq!(shown_conflict(&app), Some(2));
        let _ = app.update(Message::ConflictApplyToAll(true));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Rename));
        assert!(app.dialog.is_none());
        assert_eq!(app.transfers.policy(), ConflictPolicy::Rename);
    }

    #[test]
    fn conflicts_wait_for_other_dialogs_and_come_back_until_answered() {
        let mut app = app(Layout::Modern);
        let other = || Dialog::NewSiteFolder {
            parent: String::new(),
            name: String::new(),
        };
        app.dialog = Some(other());
        wait_for_decisions(&mut app, &[(1, None, 1), (2, None, 2)]);
        assert_eq!(app.dialog, Some(other()));
        let _ = app.update(Message::DialogCancelled);
        assert_eq!(shown_conflict(&app), Some(1));

        // A dialog that takes the place of a shown conflict does not lose it.
        app.dialog = Some(other());
        let _ = app.update(Message::DialogCancelled);
        assert_eq!(shown_conflict(&app), Some(1));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Skip));
        assert_eq!(shown_conflict(&app), Some(2));
        let _ = app.update(Message::DialogCancelled);
        assert!(app.dialog.is_none());
        assert!(app.conflicts.is_empty());
    }

    #[test]
    fn answers_for_all_cover_only_conflicts_of_their_kind() {
        let mut app = app(Layout::Modern);
        let other = |name: &str| Some(ExistingName::DiffersInCase(name.to_string()));
        wait_for_decisions(
            &mut app,
            &[
                (1, None, 1),
                (2, other("A.txt"), 7),
                (3, other("B.txt"), 7),
                (4, other("C.txt"), 8),
                (5, None, 5),
                (6, Some(ExistingName::Unknown), 7),
            ],
        );
        assert_eq!(shown_conflict(&app), Some(1));
        let _ = app.update(Message::ConflictApplyToAll(true));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Overwrite));
        assert_eq!(app.transfers.policy(), ConflictPolicy::Overwrite);
        // The plain conflict 5 is decided, the spelling conflicts still ask.
        assert_eq!(shown_conflict(&app), Some(2));
        let _ = app.update(Message::ConflictApplyToAll(true));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Skip));
        // 3 and 6 belong to the same run as 2, 4 to another one.
        assert_eq!(shown_conflict(&app), Some(4));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Skip));
        assert!(app.dialog.is_none());
        assert!(app.conflicts.is_empty());
    }

    #[test]
    fn resuming_for_all_still_asks_before_replacing_a_name_in_another_spelling() {
        let root =
            std::env::temp_dir().join(format!("hoplix-app-resume-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (source, target) = (root.join("source"), root.join("target"));
        for (directory, files) in [
            (&source, [("a.txt", "new a"), ("b.txt", "new b")]),
            (&target, [("A.txt", "other"), ("b.txt", "new")]),
        ] {
            std::fs::create_dir_all(directory).expect("creating a folder failed");
            for (name, content) in files {
                std::fs::write(directory.join(name), content).expect("writing failed");
            }
        }
        let ignores_case = target.join("a.txt").exists();
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();

        let mut app = app(Layout::Modern);
        let mut events = app.transfers.subscribe();
        let run = app.transfers.new_run();
        for name in ["b.txt", "a.txt"] {
            let request = TransferRequest {
                source: Arc::new(LocalFileSystem),
                source_path: text(&source.join(name)),
                target: Arc::new(LocalFileSystem),
                target_directory: text(&target),
                target_name: None,
            };
            let options = JobOptions {
                case_check: hoplix_core::CaseCheck::Clash,
                run: Some(run),
                ..JobOptions::default()
            };
            app.transfers.add_with(request, options);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("creating the test runtime failed");
        runtime.spawn(app.transfers.clone().drive());
        let mut next_event = || {
            runtime
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(10), events.recv()).await
                })
                .expect("the transfers did not go on in time")
                .expect("the transfer queue stopped")
        };

        // Both conflicts wait at the same time, the one about the same name is shown first.
        let mut conflicts = Vec::new();
        while conflicts.len() < if ignores_case { 2 } else { 1 } {
            match next_event() {
                TransferEvent::Conflict(conflict) => conflicts.push(conflict),
                event => {
                    let _ = app.update(Message::TransferEvent(event));
                }
            }
        }
        conflicts.sort_by_key(|conflict| conflict.existing_name != Some(ExistingName::Same));
        app.transfer_jobs = app.transfers.snapshots();
        for conflict in conflicts.clone() {
            let _ = app.update(Message::TransferEvent(TransferEvent::Conflict(conflict)));
        }
        assert_eq!(conflicts[0].existing_name, Some(ExistingName::Same));
        let _ = app.update(Message::ConflictApplyToAll(true));
        let _ = app.update(Message::ConflictAnswered(ConflictDecision::Resume));
        if ignores_case {
            assert_eq!(shown_conflict(&app), Some(conflicts[1].job));
            let _ = app.update(Message::ConflictAnswered(ConflictDecision::Skip));
        }
        assert!(app.dialog.is_none());
        while !app
            .transfers
            .snapshots()
            .iter()
            .all(|job| job.status.is_finished())
        {
            let event = next_event();
            let _ = app.update(Message::TransferEvent(event));
        }

        let read = |name: &str| std::fs::read_to_string(target.join(name)).expect("missing");
        assert_eq!(read("A.txt"), "other");
        assert_eq!(read("b.txt"), "new b");
        if !ignores_case {
            assert_eq!(read("a.txt"), "new a");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_names_in_another_spelling_default_to_skipping() {
        let conflict = |existing_name| Conflict {
            job: 1,
            target_path: "/srv/a.txt".to_string(),
            source_size: 1,
            target_size: 1,
            can_resume: false,
            existing_name,
            run: 1,
        };
        let cases = [
            (None, ConflictDecision::Overwrite),
            (Some(ExistingName::Same), ConflictDecision::Overwrite),
            (Some(ExistingName::Unknown), ConflictDecision::Overwrite),
            (
                Some(ExistingName::DiffersInCase("A.txt".to_string())),
                ConflictDecision::Skip,
            ),
        ];
        for (existing_name, decision) in cases {
            assert_eq!(default_decision(&conflict(existing_name)), decision);
        }
    }

    #[test]
    fn finished_events_update_the_list() {
        let mut app = app(Layout::Modern);
        let snapshot = hoplix_core::JobSnapshot {
            id: 7,
            name: "x".to_string(),
            source_path: "x".to_string(),
            target_path: "/folder0/x".to_string(),
            is_directory: false,
            status: JobStatus::Running,
            transferred: 0,
            existing_bytes: 0,
            total: Some(1),
            files_done: 0,
            files_total: Some(1),
            skipped: 0,
            rejected: Vec::new(),
            bytes_per_second: 0.0,
            current_file: None,
            checksum: None,
            elapsed: std::time::Duration::ZERO,
        };
        let _ = app.update(Message::TransferEvent(TransferEvent::Updated(
            snapshot.clone(),
        )));
        assert_eq!(app.transfer_jobs.len(), 1);
        let done = hoplix_core::JobSnapshot {
            status: JobStatus::Completed,
            ..snapshot
        };
        let _ = app.update(Message::TransferEvent(TransferEvent::Updated(done)));
        assert_eq!(app.transfer_jobs[0].status, JobStatus::Completed);
        let _ = app.update(Message::TransferEvent(TransferEvent::Removed(7)));
        assert!(app.transfer_jobs.is_empty());
    }
}
