use std::sync::Arc;

use hoplix_core::{JobId, JobStatus};
use iced::advanced::widget::operation::{self, Operation, Outcome};
use iced::advanced::widget::{self, operate};
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::{Point, Rectangle, Task, Vector};

use crate::app::{Hoplix, LoadState, MenuId, Message, Page, Tab, TabId, TabMessage};
use crate::batch_rename::{self, BatchRenameMessage};
use crate::commands::Action;
use crate::preview::PreviewMessage;
use crate::search::SearchMessage;
use crate::settings::Layout;
use crate::transfers::{Direction, TransferAction, same_location};
use crate::ui;

// Constants

const KEYBOARD_INDENT: f32 = 32.0;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextTarget {
    Entries(TabId),
    Folder(TabId),
    Result(TabId),
    Transfer(JobId),
}

#[derive(Debug, Clone)]
pub enum ContextMessage {
    Row(TabId, usize),
    ResultRow(TabId, usize),
    Open(ContextTarget, Point),
    Keyboard(ContextTarget, Point),
    OpenTarget(JobId),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContextState {
    pub position: Point,
    pub highlighted: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum ContextItem {
    Entry {
        label: String,
        shortcut: Option<String>,
        message: Option<Box<Message>>,
    },
    Separator,
}

impl ContextItem {
    pub fn message(&self) -> Option<&Message> {
        match self {
            Self::Entry { message, .. } => message.as_deref(),
            Self::Separator => None,
        }
    }
}

// Items

impl Hoplix {
    pub fn context_target(&self) -> Option<ContextTarget> {
        match self.menu {
            Some(MenuId::Context(target)) => Some(target),
            _ => None,
        }
    }

    fn item(
        &self,
        label: impl Into<String>,
        action: Option<Action>,
        message: Option<Message>,
    ) -> ContextItem {
        ContextItem::Entry {
            label: label.into(),
            shortcut: action
                .as_ref()
                .and_then(|action| self.shortcut_text(action)),
            message: message.map(Box::new),
        }
    }

    pub fn context_items(&self, target: ContextTarget) -> Vec<ContextItem> {
        let items = match target {
            ContextTarget::Entries(id) => self.entry_items(id),
            ContextTarget::Folder(id) => self.folder_items(id),
            ContextTarget::Result(id) => self.result_items(id),
            ContextTarget::Transfer(job) => self.transfer_items(job),
        };
        tidy(items)
    }

    fn entry_items(&self, id: TabId) -> Vec<ContextItem> {
        let Some(tab) = self.tab_by_id(id).filter(|tab| is_ready(tab)) else {
            return Vec::new();
        };
        let strings = &self.strings;
        let single = tab.selected_entry();
        let entries = tab.selected_entries();
        let mut items = Vec::new();
        if let Some(index) = tab.selection.last().copied().filter(|_| single.is_some()) {
            let label = if single.is_some_and(|entry| entry.is_directory()) {
                "context.open_folder"
            } else {
                "context.open"
            };
            items.push(self.item(
                strings.get(label),
                Some(Action::Open),
                Some(Message::Tab(id, TabMessage::Open(index))),
            ));
        }
        if entries.iter().any(|entry| !entry.is_directory()) {
            let file = single.filter(|entry| !entry.is_directory());
            items.push(self.item(
                strings.get("operation.edit"),
                Some(Action::Edit),
                file.map(|_| Message::Tab(id, TabMessage::Edit)),
            ));
            items.push(self.preview_item());
        }
        items.push(ContextItem::Separator);
        items.extend(self.transfer_entries(tab));
        items.push(ContextItem::Separator);
        if entries.len() >= 2 {
            items.push(
                self.item(
                    strings.get("command.batch_rename"),
                    Some(Action::BatchRename),
                    batch_rename::can_open(tab)
                        .then_some(Message::BatchRename(BatchRenameMessage::Open(Some(id)))),
                ),
            );
        } else {
            items.push(self.item(
                strings.get("operation.rename"),
                Some(Action::Rename),
                single.map(|_| Message::Tab(id, TabMessage::Rename)),
            ));
        }
        items.push(self.item(
            strings.get("operation.delete"),
            Some(Action::Delete),
            Some(Message::Tab(id, TabMessage::Delete)),
        ));
        items.push(ContextItem::Separator);
        items.push(self.item(
            strings.get("command.copy_path"),
            Some(Action::CopyPath),
            Some(Message::RunAction(Action::CopyPath)),
        ));
        items.push(self.item(
            strings.get("command.properties"),
            Some(Action::Properties),
            single.map(|_| Message::RunAction(Action::Properties)),
        ));
        items
    }

    fn folder_items(&self, id: TabId) -> Vec<ContextItem> {
        let Some(tab) = self.tab_by_id(id) else {
            return Vec::new();
        };
        let strings = &self.strings;
        let ready = is_ready(tab);
        let connected = tab.is_open();
        vec![
            self.item(
                strings.get("operation.new_folder"),
                Some(Action::NewFolder),
                ready.then_some(Message::Tab(id, TabMessage::NewFolder)),
            ),
            self.item(
                strings.get("browser.refresh"),
                Some(Action::Refresh),
                connected.then_some(Message::Tab(id, TabMessage::Refresh)),
            ),
            ContextItem::Separator,
            self.item(
                strings.get("command.copy_path"),
                Some(Action::CopyPath),
                connected.then_some(Message::RunAction(Action::CopyPath)),
            ),
            self.item(
                strings.get("command.properties"),
                Some(Action::Properties),
                ready.then_some(Message::RunAction(Action::Properties)),
            ),
        ]
    }

    fn result_items(&self, id: TabId) -> Vec<ContextItem> {
        let Some(tab) = self.tab_by_id(id) else {
            return Vec::new();
        };
        let Some(index) = tab.search.as_ref().and_then(|results| results.selected) else {
            return Vec::new();
        };
        let mut items = vec![
            self.item(
                self.strings.get("context.show_in_folder"),
                None,
                Some(Message::Search(SearchMessage::Reveal(id, index))),
            ),
            ContextItem::Separator,
        ];
        items.extend(self.transfer_entries(tab));
        items
    }

    fn transfer_items(&self, job: JobId) -> Vec<ContextItem> {
        let Some(snapshot) = self.transfer_jobs.iter().find(|item| item.id == job) else {
            return Vec::new();
        };
        let strings = &self.strings;
        let mut items: Vec<ContextItem> = job_actions(self, job, &snapshot.status)
            .into_iter()
            .map(|(key, action)| self.item(strings.get(key), None, Some(Message::Transfer(action))))
            .collect();
        if self.target_tab(job).is_some() || self.target_is_local(job) {
            items.push(ContextItem::Separator);
            items.push(self.item(
                strings.get("context.open_target"),
                None,
                Some(Message::ContextMenu(ContextMessage::OpenTarget(job))),
            ));
        }
        items
    }

    fn preview_item(&self) -> ContextItem {
        let label = self.strings.get("context.preview");
        let label = if self.preview.open {
            format!("✓ {label}")
        } else {
            label.to_string()
        };
        self.item(
            label,
            Some(Action::TogglePreview),
            Some(Message::Preview(PreviewMessage::Toggle)),
        )
    }

    fn transfer_entries(&self, tab: &Tab) -> Vec<ContextItem> {
        let strings = &self.strings;
        let id = tab.id;
        let can_transfer = !tab.transfer_sources().is_empty();
        let mut items = Vec::new();
        let other = (self.settings.layout == Layout::Classic && self.panes.len() > 1)
            .then(|| self.other_pane_tab(id))
            .flatten()
            .and_then(|other| self.tab_by_id(other));
        if let Some(target) = other {
            let key = match direction(tab, target) {
                Direction::Download => "context.download_other",
                Direction::Upload => "context.upload_other",
                Direction::Copy => "transfer.copy_to_other",
            };
            items.push(
                self.item(
                    strings.get(key),
                    Some(Action::CopyToOtherSide),
                    (can_transfer && target.is_open())
                        .then_some(Message::Tab(id, TabMessage::CopyToOtherPane)),
                ),
            );
        }
        for (to, name) in self.transfer_destinations(id) {
            let Some(target) = self.tab_by_id(to) else {
                continue;
            };
            if other.is_some_and(|other| same_location(other, target)) {
                continue;
            }
            let key = match direction(tab, target) {
                Direction::Download => "context.download_to",
                Direction::Upload => "context.upload_to",
                Direction::Copy => "context.copy_to",
            };
            items.push(self.item(
                strings.format(key, &[("name", &name)]),
                None,
                can_transfer.then_some(Message::TransferTo { from: id, to }),
            ));
        }
        items
    }

    // Targets

    fn target_tab(&self, job: JobId) -> Option<TabId> {
        let target = self.transfer_targets.get(&job)?;
        let matches = |tab: &&Tab| {
            std::ptr::addr_eq(
                Arc::as_ptr(&tab.file_system),
                Arc::as_ptr(&target.file_system),
            )
        };
        let mut tabs = self.panes.iter().flat_map(|pane| pane.tabs.iter());
        tabs.clone()
            .filter(matches)
            .find(|tab| tab.shows_folder(&target.directory))
            .or_else(|| self.focused_tab().filter(matches))
            .or_else(|| tabs.find(matches))
            .map(|tab| tab.id)
    }

    fn target_is_local(&self, job: JobId) -> bool {
        self.transfer_targets
            .get(&job)
            .is_some_and(|target| target.file_system.label().is_none())
    }

    // Update

    pub(crate) fn update_context(&mut self, message: ContextMessage) -> Task<Message> {
        match message {
            ContextMessage::Row(id, index) => {
                if let Some((pane, position)) = self.locate(id) {
                    self.panes[pane].active = position;
                    self.focused_pane = pane;
                }
                if let Some(tab) = self.tab_mut(id)
                    && !tab.is_selected(index)
                {
                    tab.selection = vec![index];
                    tab.anchor = Some(index);
                    tab.cursor = Some(index);
                }
            }
            ContextMessage::ResultRow(id, index) => {
                if let Some((pane, position)) = self.locate(id) {
                    self.panes[pane].active = position;
                    self.focused_pane = pane;
                }
                if let Some(results) = self.tab_mut(id).and_then(|tab| tab.search.as_mut()) {
                    results.selected = Some(index);
                }
            }
            ContextMessage::Open(target, position) => {
                if let ContextTarget::Folder(id) = target {
                    if let Some((pane, position)) = self.locate(id) {
                        self.panes[pane].active = position;
                        self.focused_pane = pane;
                    }
                    if let Some(tab) = self.tab_mut(id) {
                        tab.clear_selection();
                    }
                }
                self.show_context(target, position, None);
            }
            ContextMessage::Keyboard(target, position) => {
                let first = self
                    .context_items(target)
                    .iter()
                    .position(|item| item.message().is_some());
                self.show_context(target, position, first);
            }
            ContextMessage::OpenTarget(job) => return self.open_transfer_target(job),
        }
        Task::none()
    }

    fn show_context(&mut self, target: ContextTarget, position: Point, highlighted: Option<usize>) {
        if self.context_items(target).is_empty() {
            self.menu = None;
            return;
        }
        self.menu = Some(MenuId::Context(target));
        self.context = ContextState {
            position,
            highlighted,
        };
    }

    pub(crate) fn open_context_for_selection(&mut self) -> Task<Message> {
        if self.page != Page::Browser {
            return Task::none();
        }
        let Some(tab) = self.focused_tab().filter(|tab| tab.search.is_none()) else {
            return Task::none();
        };
        let target = if tab.selection.is_empty() {
            ContextTarget::Folder(tab.id)
        } else {
            ContextTarget::Entries(tab.id)
        };
        let visible = self.visible_indices(tab);
        let row = tab
            .cursor
            .filter(|index| tab.is_selected(*index))
            .or_else(|| tab.selection.last().copied())
            .map(|index| match &visible {
                Some(visible) => visible.iter().position(|item| *item == index).unwrap_or(0),
                None => index,
            });
        let fallback = Point::new(self.window.width / 3.0, self.window.height / 3.0);
        operate(ViewportQuery::new(ui::entry_list_id(tab.id))).map(move |found| {
            let position = found.map_or(fallback, |viewport| viewport.anchor(row));
            Message::ContextMenu(ContextMessage::Keyboard(target, position))
        })
    }

    // Keys

    pub(crate) fn context_key(
        &mut self,
        target: ContextTarget,
        key: &Key,
    ) -> Option<Task<Message>> {
        match key {
            Key::Named(Named::Escape) => {
                self.menu = None;
                Some(Task::none())
            }
            Key::Named(Named::ArrowUp | Named::ArrowDown) => {
                let enabled: Vec<usize> = self
                    .context_items(target)
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.message().is_some())
                    .map(|(index, _)| index)
                    .collect();
                let current = self
                    .context
                    .highlighted
                    .and_then(|index| enabled.iter().position(|item| *item == index));
                let last = enabled.len().checked_sub(1)?;
                let next = match (current, key) {
                    (None, Key::Named(Named::ArrowUp)) => last,
                    (None, _) => 0,
                    (Some(position), Key::Named(Named::ArrowUp)) => {
                        position.checked_sub(1).unwrap_or(last)
                    }
                    (Some(position), _) => (position + 1) % enabled.len(),
                };
                self.context.highlighted = Some(enabled[next]);
                Some(Task::none())
            }
            Key::Named(Named::Enter | Named::Space) => {
                let message = self
                    .context
                    .highlighted
                    .and_then(|index| self.context_items(target).into_iter().nth(index))
                    .and_then(|item| item.message().cloned());
                self.menu = None;
                Some(match message {
                    Some(message) => self.update(message),
                    None => Task::none(),
                })
            }
            Key::Named(Named::Shift | Named::Control | Named::Alt | Named::Super) => {
                Some(Task::none())
            }
            _ => {
                self.menu = None;
                None
            }
        }
    }

    // Transfers

    fn open_transfer_target(&mut self, job: JobId) -> Task<Message> {
        let Some(directory) = self
            .transfer_targets
            .get(&job)
            .map(|target| target.directory.clone())
        else {
            return Task::none();
        };
        if let Some(id) = self.target_tab(job) {
            if let Some((pane, position)) = self.locate(id) {
                self.panes[pane].active = position;
                self.focused_pane = pane;
            }
            return self.navigate(id, directory);
        }
        if self.target_is_local(job) {
            return self.open_local_tab(self.focused_pane, Some(directory));
        }
        Task::none()
    }
}

// Viewport

#[derive(Debug, Clone)]
struct ListViewport {
    bounds: Rectangle,
    offset: Vector,
    rows: Vec<Rectangle>,
}

impl ListViewport {
    fn anchor(&self, row: Option<usize>) -> Point {
        let x = self.bounds.x + KEYBOARD_INDENT;
        let Some(row) = row.and_then(|row| self.rows.get(row)) else {
            return Point::new(x, self.bounds.y + KEYBOARD_INDENT);
        };
        let bottom = row.y + row.height - self.offset.y;
        Point::new(
            x,
            bottom.clamp(self.bounds.y, self.bounds.y + self.bounds.height),
        )
    }
}

struct ViewportQuery {
    id: widget::Id,
    depth: usize,
    inside: Option<usize>,
    found: Option<ListViewport>,
}

impl ViewportQuery {
    fn new(id: String) -> Self {
        Self {
            id: widget::Id::from(id),
            depth: 0,
            inside: None,
            found: None,
        }
    }
}

impl Operation<Option<ListViewport>> for ViewportQuery {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<ListViewport>>)) {
        self.depth += 1;
        operate(self);
        self.depth -= 1;
        if self.inside == Some(self.depth) {
            self.inside = None;
        }
    }

    fn container(&mut self, _id: Option<&widget::Id>, bounds: Rectangle) {
        if let (Some(depth), Some(found)) = (self.inside, self.found.as_mut())
            && self.depth == depth + 2
        {
            found.rows.push(bounds);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _content: Rectangle,
        offset: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&self.id) {
            self.inside = Some(self.depth);
            self.found = Some(ListViewport {
                bounds,
                offset,
                rows: Vec::new(),
            });
        }
    }

    fn finish(&self) -> Outcome<Option<ListViewport>> {
        Outcome::Some(self.found.clone())
    }
}

// Helpers

pub(crate) fn job_actions(
    app: &Hoplix,
    job: JobId,
    status: &JobStatus,
) -> Vec<(&'static str, TransferAction)> {
    match status {
        JobStatus::Paused if app.is_waiting(job) => vec![
            ("transfer.waiting.connect", TransferAction::Connect(job)),
            ("transfer.cancel", TransferAction::Cancel(job)),
        ],
        JobStatus::Paused => vec![
            ("transfer.resume", TransferAction::Resume(job)),
            ("transfer.cancel", TransferAction::Cancel(job)),
        ],
        JobStatus::Failed(_) | JobStatus::Cancelled => vec![
            ("transfer.retry", TransferAction::Retry(job)),
            ("transfer.remove", TransferAction::Remove(job)),
        ],
        JobStatus::Completed => vec![("transfer.remove", TransferAction::Remove(job))],
        JobStatus::WaitingForDecision => vec![("transfer.cancel", TransferAction::Cancel(job))],
        JobStatus::Queued
        | JobStatus::Scanning
        | JobStatus::Running
        | JobStatus::Retrying(_)
        | JobStatus::Verifying => vec![
            ("transfer.pause", TransferAction::Pause(job)),
            ("transfer.cancel", TransferAction::Cancel(job)),
        ],
    }
}

fn is_ready(tab: &Tab) -> bool {
    tab.is_open() && tab.state != LoadState::Loading
}

fn direction(source: &Tab, target: &Tab) -> Direction {
    match (
        source.file_system.label().is_some(),
        target.file_system.label().is_some(),
    ) {
        (true, false) => Direction::Download,
        (false, true) => Direction::Upload,
        _ => Direction::Copy,
    }
}

fn tidy(items: Vec<ContextItem>) -> Vec<ContextItem> {
    let mut result: Vec<ContextItem> = Vec::with_capacity(items.len());
    for item in items {
        let separator = matches!(item, ContextItem::Separator);
        if separator
            && result
                .last()
                .is_none_or(|last| matches!(last, ContextItem::Separator))
        {
            continue;
        }
        result.push(item);
    }
    if result
        .last()
        .is_some_and(|last| matches!(last, ContextItem::Separator))
    {
        result.pop();
    }
    result
}
