use hoplix_core::shown_name;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::theme::Mode;
use iced::widget::operation;
use iced::widget::scrollable::Viewport;
use iced::{Task, widget};

use crate::app::{Hoplix, LoadState, MenuId, Message, Page, SiteSelection, Tab, TabId, TabMessage};
use crate::batch_rename::BatchRenameMessage;
use crate::compare::CompareMessage;
use crate::copy_path;
use crate::file_list::{BookmarkChoice, ListMessage};
use crate::preview::PreviewMessage;
use crate::properties::PropertiesMessage;
use crate::search::SearchMessage;
use crate::session::TabOrigin;
use crate::settings::{Layout, ThemePreference};
use crate::shortcuts::{self, Keymap, Shortcut};
use crate::transfers::TransferAction;
use crate::ui;
use crate::watch::WatchMessage;

// Constants

pub const PALETTE_INPUT: &str = "command-palette";
pub const MAX_PALETTE_ITEMS: usize = 12;
const PAGE_STEP: isize = 10;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    CommandPalette,
    Connect,
    Sites,
    Settings,
    NewTab,
    CloseTab,
    NextTab,
    PreviousTab,
    Refresh,
    Up,
    Open,
    Edit,
    NewFolder,
    Rename,
    BatchRename,
    Delete,
    SelectAll,
    ToggleTheme,
    ToggleLayout,
    ToggleTransfers,
    Compare,
    Synchronise,
    WatchFolder,
    StopWatching,
    Filter,
    SearchSubfolders,
    Back,
    Forward,
    AddBookmark,
    EditBookmarks,
    OpenBookmark(String),
    Properties,
    TogglePreview,
    CopyPath,
    ContextMenu,
    ConnectSite(String),
    EditSite(String),
    EditCurrentSite,
    CopyToOtherSide,
    ConnectRecent(usize),
    MoveSelection { delta: isize, extend: bool },
    SelectEdge { last: bool, extend: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Palette {
    pub query: String,
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub action: Action,
    pub label: String,
    pub shortcut: Option<String>,
}

// Keys

#[cfg(test)]
pub fn action_for_key(key: &Key, modifiers: Modifiers) -> Option<Action> {
    keymap_action(&Keymap::default(), key, modifiers)
}

pub fn keymap_action(keymap: &Keymap, key: &Key, modifiers: Modifiers) -> Option<Action> {
    Shortcut::from_key(key, modifiers)
        .and_then(|shortcut| keymap.action_for(&shortcut))
        .or_else(|| navigation_action(key, modifiers))
}

fn navigation_action(key: &Key, modifiers: Modifiers) -> Option<Action> {
    if modifiers.command() || modifiers.alt() {
        return None;
    }
    let extend = modifiers.shift();
    let Key::Named(named) = key.as_ref() else {
        return None;
    };
    match named {
        Named::ArrowUp => Some(Action::MoveSelection { delta: -1, extend }),
        Named::ArrowDown => Some(Action::MoveSelection { delta: 1, extend }),
        Named::PageUp => Some(Action::MoveSelection {
            delta: -PAGE_STEP,
            extend,
        }),
        Named::PageDown => Some(Action::MoveSelection {
            delta: PAGE_STEP,
            extend,
        }),
        Named::Home => Some(Action::SelectEdge {
            last: false,
            extend,
        }),
        Named::End => Some(Action::SelectEdge { last: true, extend }),
        _ => None,
    }
}

// Matching

pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u32> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        return Some(0);
    }
    let candidate: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0u32;
    let mut position = 0usize;
    let mut previous: Option<usize> = None;
    for wanted in query {
        let found = (position..candidate.len()).find(|&index| candidate[index] == wanted)?;
        let at_word_start = found == 0 || !candidate[found - 1].is_alphanumeric();
        score += 1;
        if at_word_start {
            score += 8;
        }
        if previous.is_some_and(|last| last + 1 == found) {
            score += 5;
        }
        score = score.saturating_sub(u32::try_from(found - position).unwrap_or(u32::MAX).min(3));
        previous = Some(found);
        position = found + 1;
    }
    Some(score)
}

// Palette

impl Hoplix {
    pub fn palette_items(&self) -> Vec<PaletteItem> {
        let query = self
            .palette
            .as_ref()
            .map(|palette| palette.query.as_str())
            .unwrap_or_default();
        let strings = &self.strings;
        let mut actions: Vec<(Action, String)> = [
            Action::Connect,
            Action::Sites,
            Action::Settings,
            Action::NewTab,
            Action::CloseTab,
            Action::NextTab,
            Action::PreviousTab,
            Action::Refresh,
            Action::Up,
            Action::NewFolder,
            Action::Rename,
            Action::BatchRename,
            Action::Edit,
            Action::Delete,
            Action::SelectAll,
            Action::ToggleTheme,
            Action::ToggleLayout,
            Action::ToggleTransfers,
            Action::Compare,
            Action::Synchronise,
            Action::WatchFolder,
            Action::Filter,
            Action::SearchSubfolders,
            Action::Back,
            Action::Forward,
            Action::AddBookmark,
            Action::EditBookmarks,
            Action::Properties,
            Action::TogglePreview,
            Action::CopyPath,
            Action::Open,
            Action::CopyToOtherSide,
            Action::ContextMenu,
            Action::EditCurrentSite,
        ]
        .into_iter()
        .filter(|action| self.palette_offers(action))
        .filter_map(|action| {
            let label = shortcuts::bindable_for(&action)?.label;
            Some((action, strings.get(label).to_string()))
        })
        .collect();
        if self.watch.is_some() {
            actions.push((
                Action::StopWatching,
                strings.get("command.stop_watch").to_string(),
            ));
        }
        if let Some(bookmarks) = self.focused_tab().and_then(|tab| self.tab_bookmarks(tab)) {
            actions.extend(bookmarks.items.iter().map(|bookmark| {
                (
                    Action::OpenBookmark(bookmark.path.clone()),
                    strings.format(
                        "command.open_bookmark",
                        &[("name", &shown_name(&bookmark.name))],
                    ),
                )
            }));
        }
        let connecting = self.connect_form.connecting;
        actions.extend(
            self.sites
                .sorted()
                .into_iter()
                .filter(|_| !connecting)
                .map(|site| {
                    (
                        Action::ConnectSite(site.id.clone()),
                        strings.format(
                            "command.connect_site",
                            &[("name", &shown_name(&site.display_path()))],
                        ),
                    )
                }),
        );
        actions.extend(self.sites.sorted().into_iter().map(|site| {
            (
                Action::EditSite(site.id.clone()),
                strings.format(
                    "command.edit_site",
                    &[("name", &shown_name(&site.display_path()))],
                ),
            )
        }));
        actions.extend(
            self.recent
                .entries
                .iter()
                .enumerate()
                .filter(|_| !connecting)
                .map(|(index, entry)| {
                    (
                        Action::ConnectRecent(index),
                        strings.format(
                            "command.connect_recent",
                            &[("name", &shown_name(&entry.label()))],
                        ),
                    )
                }),
        );
        let mut scored: Vec<(u32, usize, PaletteItem)> = actions
            .into_iter()
            .enumerate()
            .filter_map(|(order, (action, label))| {
                let score = fuzzy_score(query, &label)?;
                Some((
                    score,
                    order,
                    PaletteItem {
                        shortcut: self.shortcut_text(&action),
                        action,
                        label,
                    },
                ))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(MAX_PALETTE_ITEMS)
            .map(|(_, _, item)| item)
            .collect()
    }

    fn palette_offers(&self, action: &Action) -> bool {
        let tab = self.focused_tab();
        let searching = tab.is_some_and(|tab| tab.search.is_some());
        let selected = tab.is_some_and(Tab::has_transfer_sources);
        match action {
            _ if searching && acts_on_entries(action) => false,
            Action::Open | Action::ContextMenu => selected,
            Action::CopyToOtherSide => {
                selected && tab.is_some_and(|tab| self.other_side_target(tab.id).is_some())
            }
            Action::EditCurrentSite => {
                tab.is_some_and(|tab| matches!(tab.origin, TabOrigin::Site(_)))
            }
            _ => true,
        }
    }

    pub(crate) fn open_palette(&mut self) -> Task<Message> {
        self.palette = Some(Palette::default());
        operation::focus(PALETTE_INPUT)
    }

    pub(crate) fn update_palette(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::PaletteQuery(query) => {
                if let Some(palette) = &mut self.palette {
                    palette.query = query;
                    palette.selected = 0;
                }
            }
            Message::PaletteMove(delta) => {
                let count = self.palette_items().len();
                if let Some(palette) = &mut self.palette
                    && count > 0
                {
                    palette.selected = palette.selected.saturating_add_signed(delta).min(count - 1);
                }
            }
            Message::PaletteSubmitted => {
                let selected = self.palette.as_ref().map_or(0, |palette| palette.selected);
                let item = self.palette_items().into_iter().nth(selected);
                self.palette = None;
                if let Some(item) = item {
                    return self.run_action(item.action);
                }
            }
            Message::PaletteClosed => self.palette = None,
            _ => {}
        }
        Task::none()
    }

    // Keys

    pub(crate) fn handle_key(
        &mut self,
        key: &Key,
        modifiers: Modifiers,
        captured: bool,
    ) -> Task<Message> {
        if let Some(task) = self.capture_key(key, modifiers) {
            return task;
        }
        let escape = matches!(key, Key::Named(Named::Escape));
        if self.palette.is_some() {
            return match key {
                Key::Named(Named::Escape) => {
                    self.palette = None;
                    Task::none()
                }
                Key::Named(Named::ArrowUp) => self.update_palette(Message::PaletteMove(-1)),
                Key::Named(Named::ArrowDown) => self.update_palette(Message::PaletteMove(1)),
                _ => Task::none(),
            };
        }
        if let Some(MenuId::Context(target)) = self.menu
            && let Some(task) = self.context_key(target, key)
        {
            return task;
        }
        if escape && self.menu.is_some() {
            self.menu = None;
            return Task::none();
        }
        if matches!(key, Key::Named(Named::Tab)) && !modifiers.command() && !modifiers.alt() {
            return move_focus(modifiers.shift(), self.dialog.is_some());
        }
        if self.dialog.is_some() {
            if escape {
                return self.update(Message::DialogCancelled);
            }
            if !captured && matches!(key, Key::Named(Named::Enter)) {
                return self.update(Message::DialogConfirmed);
            }
            return Task::none();
        }
        let Some(action) = keymap_action(&self.settings.shortcuts, key, modifiers) else {
            if escape && !captured && self.page != Page::Browser {
                self.page = Page::Browser;
            } else if escape && self.page == Page::Browser {
                self.clear_focused_filter();
            }
            return Task::none();
        };
        if action == Action::CommandPalette {
            return self.open_palette();
        }
        if matches!(action, Action::Filter | Action::SearchSubfolders) && self.page == Page::Browser
        {
            return self.run_action(action);
        }
        if captured || self.page != Page::Browser {
            return Task::none();
        }
        let inputs: Vec<String> = self
            .panes
            .iter()
            .filter_map(|pane| pane.active_tab())
            .map(|tab| ui::path_input_id(tab.id))
            .collect();
        unless_focused(inputs, action)
    }

    // Actions

    pub(crate) fn run_action(&mut self, action: Action) -> Task<Message> {
        if let Some(id) = self
            .focused_tab()
            .filter(|tab| tab.search.is_some())
            .map(|tab| tab.id)
            && let Some(task) = self.run_result_action(id, &action)
        {
            return task;
        }
        let focused = self.focused_tab().map(|tab| tab.id);
        let on_tab = |message: TabMessage| match focused {
            Some(id) => Message::Tab(id, message),
            None => Message::PaletteClosed,
        };
        match action {
            Action::CommandPalette => return self.open_palette(),
            Action::Connect => self.page = Page::Connect,
            Action::Sites => self.page = Page::Sites,
            Action::Settings => self.page = Page::Settings,
            Action::NewTab => return self.update(Message::NewTab(self.focused_pane)),
            Action::CloseTab => {
                if let Some(id) = focused {
                    return self.update(Message::CloseTab(id));
                }
            }
            Action::NextTab => self.cycle_tab(1),
            Action::PreviousTab => self.cycle_tab(-1),
            Action::Refresh => return self.update(on_tab(TabMessage::Refresh)),
            Action::Up => return self.update(on_tab(TabMessage::Up)),
            Action::NewFolder => return self.update(on_tab(TabMessage::NewFolder)),
            Action::Rename => return self.update(on_tab(TabMessage::Rename)),
            Action::BatchRename => {
                return self.update(Message::BatchRename(BatchRenameMessage::Open(None)));
            }
            Action::Edit => return self.update(on_tab(TabMessage::Edit)),
            Action::Delete => return self.update(on_tab(TabMessage::Delete)),
            Action::Open => {
                if let Some(index) = self
                    .focused_tab()
                    .and_then(|tab| tab.selection.last().copied())
                {
                    return self.update(on_tab(TabMessage::Open(index)));
                }
            }
            Action::SelectAll => {
                let visible = self.focused_tab().and_then(|tab| self.visible_indices(tab));
                if let Some(tab) = self.focused_tab_mut() {
                    tab.selection = visible.unwrap_or_else(|| (0..tab.entries.len()).collect());
                    tab.anchor = tab.selection.first().copied();
                    tab.cursor = tab.selection.last().copied();
                }
            }
            Action::ToggleTheme => {
                let theme = if self.effective_mode() == Mode::Dark {
                    ThemePreference::Light
                } else {
                    ThemePreference::Dark
                };
                return self.update(Message::ThemeSelected(theme));
            }
            Action::ToggleLayout => {
                let layout = match self.settings.layout {
                    Layout::Modern => Layout::Classic,
                    Layout::Classic => Layout::Modern,
                };
                return self.update(Message::LayoutSelected(layout));
            }
            Action::ToggleTransfers => {
                return self.update(Message::Transfer(TransferAction::TogglePanel));
            }
            Action::Compare => return self.update(Message::Compare(CompareMessage::Toggle)),
            Action::Synchronise => return self.update(Message::Compare(CompareMessage::OpenSync)),
            Action::WatchFolder => return self.update(Message::Watch(WatchMessage::Open(None))),
            Action::StopWatching => return self.update(Message::Watch(WatchMessage::Stop)),
            Action::Filter => return self.focus_filter(),
            Action::SearchSubfolders => return self.update(Message::Search(SearchMessage::Open)),
            Action::Back => {
                if let Some(id) = focused {
                    return self.update(Message::List(ListMessage::Back(id)));
                }
            }
            Action::Forward => {
                if let Some(id) = focused {
                    return self.update(Message::List(ListMessage::Forward(id)));
                }
            }
            Action::AddBookmark => {
                if let Some(id) = focused {
                    return self.update(Message::List(ListMessage::Bookmark(
                        id,
                        BookmarkChoice::Add,
                    )));
                }
            }
            Action::EditBookmarks => {
                if let Some(id) = focused {
                    return self.update(Message::List(ListMessage::Bookmark(
                        id,
                        BookmarkChoice::Edit,
                    )));
                }
            }
            Action::OpenBookmark(path) => {
                if let Some(id) = focused {
                    return self.update(Message::List(ListMessage::Bookmark(
                        id,
                        BookmarkChoice::Open(path),
                    )));
                }
            }
            Action::Properties => return self.update(Message::Properties(PropertiesMessage::Open)),
            Action::TogglePreview => return self.update(Message::Preview(PreviewMessage::Toggle)),
            Action::CopyPath => return self.copy_paths(),
            Action::ContextMenu => return self.open_context_for_selection(),
            Action::ConnectSite(id) => return self.update(Message::SiteConnect(id)),
            Action::EditSite(id) => {
                self.menu = None;
                self.page = Page::Sites;
                return self.update(Message::SiteSelected(SiteSelection::Site(id)));
            }
            Action::EditCurrentSite => {
                let origin = self.focused_tab().map(|tab| tab.origin.clone());
                self.menu = None;
                self.page = Page::Sites;
                if let Some(TabOrigin::Site(id)) = origin {
                    return self.update(Message::SiteSelected(SiteSelection::Site(id)));
                }
            }
            Action::CopyToOtherSide => return self.update(on_tab(TabMessage::CopyToOtherPane)),
            Action::ConnectRecent(index) => return self.use_recent(index, true),
            Action::MoveSelection { delta, extend } => return self.move_selection(delta, extend),
            Action::SelectEdge { last, extend } => {
                let delta = if last { isize::MAX } else { isize::MIN };
                return self.move_selection(delta, extend);
            }
        }
        Task::none()
    }

    // Shortcut texts

    pub fn shortcut_text(&self, action: &Action) -> Option<String> {
        self.settings
            .shortcuts
            .bindings_for(action)
            .first()
            .map(|shortcut| shortcut.display(&self.strings))
    }

    pub fn with_shortcut(&self, label: &str, action: &Action) -> String {
        match self.shortcut_text(action) {
            Some(shortcut) => self.strings.format(
                "shortcut.with_label",
                &[("label", label), ("shortcut", &shortcut)],
            ),
            None => label.to_string(),
        }
    }

    pub fn text_with_shortcut(&self, key: &str, action: &Action) -> String {
        if let Some(shortcut) = self.shortcut_text(action) {
            return self.strings.format(key, &[("shortcut", &shortcut)]);
        }
        let plain = format!("{key}.plain");
        if self.strings.has(&plain) {
            return self.strings.get(&plain).to_string();
        }
        let none = self.strings.get("shortcut.none").to_string();
        self.strings.format(key, &[("shortcut", &none)])
    }

    fn cycle_tab(&mut self, step: isize) {
        let Some(pane) = self.panes.get_mut(self.focused_pane) else {
            return;
        };
        let count = pane.tabs.len();
        if count > 0 {
            let next = (pane.active.cast_signed() + step).rem_euclid(count.cast_signed());
            pane.active = next.cast_unsigned();
        }
    }

    fn move_selection(&mut self, delta: isize, extend: bool) -> Task<Message> {
        let visible = self.focused_tab().and_then(|tab| self.visible_indices(tab));
        let Some(tab) = self.focused_tab_mut() else {
            return Task::none();
        };
        let Some(index) = next_index(tab, delta, visible.as_deref()) else {
            return Task::none();
        };
        if extend {
            let anchor = tab.anchor.or(tab.cursor).unwrap_or(index);
            tab.selection = (anchor.min(index)..=anchor.max(index))
                .filter(|item| {
                    visible
                        .as_ref()
                        .is_none_or(|visible| visible.binary_search(item).is_ok())
                })
                .collect();
            tab.anchor = Some(anchor);
        } else {
            tab.selection = vec![index];
            tab.anchor = Some(index);
        }
        tab.cursor = Some(index);
        let (row, count) = match &visible {
            Some(visible) => (
                visible.iter().position(|item| *item == index).unwrap_or(0),
                visible.len(),
            ),
            None => (index, tab.entries.len()),
        };
        match tab
            .viewport
            .and_then(|viewport| reveal_offset(&viewport, row, count))
        {
            Some(offset) => operation::scroll_to(
                ui::entry_list_id(tab.id),
                operation::AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            ),
            None => Task::none(),
        }
    }

    fn focused_tab_mut(&mut self) -> Option<&mut Tab> {
        let pane = self.panes.get_mut(self.focused_pane)?;
        pane.tabs.get_mut(pane.active)
    }

    // Search results

    // The results hide the rows of the folder, so commands for the selection act on the chosen
    // result instead, or not at all.
    fn run_result_action(&mut self, id: TabId, action: &Action) -> Option<Task<Message>> {
        let results = self.tab_by_id(id)?.search.as_ref()?;
        let chosen = results.selected.filter(|index| *index < results.hits.len());
        Some(match action {
            Action::MoveSelection { delta, .. } => self.move_result(id, *delta),
            Action::SelectEdge { last, .. } => {
                self.move_result(id, if *last { isize::MAX } else { isize::MIN })
            }
            Action::Open => match chosen {
                Some(index) => self.update(Message::Search(SearchMessage::Reveal(id, index))),
                None => Task::none(),
            },
            Action::CopyPath => self.copy_result_path(id),
            _ if acts_on_entries(action) => Task::none(),
            _ => return None,
        })
    }

    fn move_result(&mut self, id: TabId, delta: isize) -> Task<Message> {
        let Some(results) = self.tab_mut(id).and_then(|tab| tab.search.as_mut()) else {
            return Task::none();
        };
        let count = results.hits.len();
        let Some(last) = count.checked_sub(1) else {
            return Task::none();
        };
        let index = match results.selected {
            None if delta < 0 => last,
            None => 0,
            Some(current) => current.saturating_add_signed(delta).min(last),
        };
        results.selected = Some(index);
        match results
            .viewport
            .and_then(|viewport| reveal_offset(&viewport, index, count))
        {
            Some(offset) => operation::scroll_to(
                ui::results_list_id(id),
                operation::AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            ),
            None => Task::none(),
        }
    }

    fn copy_result_path(&mut self, id: TabId) -> Task<Message> {
        let Some(path) = self.tab_by_id(id).and_then(|tab| {
            let results = tab.search.as_ref()?;
            let path = results
                .selected
                .and_then(|index| results.hits.get(index))
                .map_or(&results.root, |hit| &hit.path);
            Some(copy_path::location(tab.file_system.as_ref(), path))
        }) else {
            return Task::none();
        };
        self.notice = Some(self.strings.get("copy_path.copied.one").to_string());
        iced::clipboard::write(path)
    }
}

// Helpers

fn acts_on_entries(action: &Action) -> bool {
    matches!(
        action,
        Action::Rename
            | Action::BatchRename
            | Action::Edit
            | Action::Delete
            | Action::SelectAll
            | Action::Properties
            | Action::ContextMenu
    )
}

pub(crate) fn reveal_offset(viewport: &Viewport, index: usize, count: usize) -> Option<f32> {
    if count == 0 {
        return None;
    }
    let row_height = viewport.content_bounds().height / count as f32;
    let top = index as f32 * row_height;
    let bottom = top + row_height;
    let offset = viewport.absolute_offset().y;
    let height = viewport.bounds().height;
    if top < offset {
        Some(top)
    } else if bottom > offset + height {
        Some(bottom - height)
    } else {
        None
    }
}

// An open dialog keeps the focus, so the fields behind it cannot be reached.
fn move_focus(backwards: bool, in_dialog: bool) -> Task<Message> {
    use iced::advanced::widget::operation::{focusable, scope};
    use iced::advanced::widget::{Id, operate};
    match (in_dialog, backwards) {
        (false, false) => operation::focus_next(),
        (false, true) => operation::focus_previous(),
        (true, false) => operate(scope(Id::new(ui::DIALOG_ID), focusable::focus_next())),
        (true, true) => operate(scope(Id::new(ui::DIALOG_ID), focusable::focus_previous())),
    }
}

fn next_index(tab: &Tab, delta: isize, visible: Option<&[usize]>) -> Option<usize> {
    if tab.entries.is_empty() || tab.state == LoadState::Disconnected {
        return None;
    }
    let Some(visible) = visible else {
        let last = tab.entries.len() - 1;
        let current = tab.cursor.or_else(|| tab.selection.last().copied());
        return Some(match current {
            None if delta < 0 => last,
            None => 0,
            Some(current) => current.saturating_add_signed(delta).min(last),
        });
    };
    let last = visible.len().checked_sub(1)?;
    let position = tab
        .cursor
        .or_else(|| tab.selection.last().copied())
        .and_then(|current| visible.iter().position(|&index| index >= current));
    let position = match position {
        None if delta < 0 => last,
        None => 0,
        Some(position) => position.saturating_add_signed(delta).min(last),
    };
    visible.get(position).copied()
}

fn unless_focused(inputs: Vec<String>, action: Action) -> Task<Message> {
    let mut task: Task<bool> = Task::done(false);
    for input in inputs {
        task = task.then(move |focused| {
            if focused {
                Task::done(true)
            } else {
                operation::is_focused(widget::Id::from(input.clone()))
            }
        });
    }
    task.then(move |focused| {
        if focused {
            Task::none()
        } else {
            Task::done(Message::RunAction(action.clone()))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pane;
    use crate::settings::Settings;
    use hoplix_core::{Entry, EntryKind};
    use iced::theme::Mode;

    fn app() -> Hoplix {
        let mut app = Hoplix::with_settings(Settings::default(), None);
        app.panes.push(Pane::default());
        let _ = app.open_local_tab(0, None);
        let tab = &mut app.panes[0].tabs[0];
        tab.path = "/data".to_string();
        tab.state = LoadState::Ready;
        tab.entries = (0..5)
            .map(|index| Entry {
                name: format!("file{index}"),
                kind: EntryKind::File,
                size: Some(1),
                modified: None,
                is_link: false,
                permissions: None,
                owner: None,
            })
            .collect();
        app
    }

    fn character(text: &str) -> Key {
        Key::Character(text.into())
    }

    // Keys

    #[test]
    fn keys_map_to_actions() {
        let none = Modifiers::default();
        assert_eq!(
            action_for_key(&character("k"), Modifiers::CTRL),
            Some(Action::CommandPalette)
        );
        assert_eq!(
            action_for_key(&character("T"), Modifiers::CTRL),
            Some(Action::NewTab)
        );
        assert_eq!(action_for_key(&character("t"), none), None);
        assert_eq!(
            action_for_key(&Key::Named(Named::Tab), Modifiers::CTRL | Modifiers::SHIFT),
            Some(Action::PreviousTab)
        );
        assert_eq!(action_for_key(&Key::Named(Named::Tab), none), None);
        assert_eq!(
            action_for_key(&Key::Named(Named::ArrowUp), Modifiers::ALT),
            Some(Action::Up)
        );
        assert_eq!(
            action_for_key(&Key::Named(Named::ArrowDown), Modifiers::SHIFT),
            Some(Action::MoveSelection {
                delta: 1,
                extend: true
            })
        );
        assert_eq!(
            action_for_key(&Key::Named(Named::F5), none),
            Some(Action::Refresh)
        );
        assert_eq!(
            action_for_key(&Key::Named(Named::Delete), none),
            Some(Action::Delete)
        );
        assert_eq!(
            action_for_key(&Key::Named(Named::F3), none),
            Some(Action::TogglePreview)
        );
        assert_eq!(
            action_for_key(&character("C"), Modifiers::CTRL | Modifiers::SHIFT),
            Some(Action::CopyPath)
        );
        assert_eq!(action_for_key(&character("c"), Modifiers::CTRL), None);
    }

    #[test]
    fn default_bindings_match_the_previous_keys() {
        let none = Modifiers::default();
        let named = |named: Named| Key::Named(named);
        let cases = [
            (character("a"), Modifiers::CTRL, Action::SelectAll),
            (character("f"), Modifiers::CTRL, Action::Filter),
            (
                character("F"),
                Modifiers::CTRL | Modifiers::SHIFT,
                Action::SearchSubfolders,
            ),
            (character("b"), Modifiers::CTRL, Action::AddBookmark),
            (character("w"), Modifiers::CTRL, Action::CloseTab),
            (character("d"), Modifiers::CTRL, Action::Compare),
            (
                character("D"),
                Modifiers::CTRL | Modifiers::SHIFT,
                Action::Synchronise,
            ),
            (named(Named::Tab), Modifiers::CTRL, Action::NextTab),
            (named(Named::ArrowLeft), Modifiers::ALT, Action::Back),
            (named(Named::ArrowRight), Modifiers::ALT, Action::Forward),
            (named(Named::Enter), Modifiers::ALT, Action::Properties),
            (named(Named::F10), Modifiers::SHIFT, Action::ContextMenu),
            (named(Named::ContextMenu), none, Action::ContextMenu),
            (named(Named::Enter), none, Action::Open),
            (named(Named::Backspace), none, Action::Up),
            (named(Named::F2), none, Action::Rename),
            (named(Named::F4), none, Action::Edit),
            (
                named(Named::PageDown),
                none,
                Action::MoveSelection {
                    delta: PAGE_STEP,
                    extend: false,
                },
            ),
            (
                named(Named::Home),
                Modifiers::SHIFT,
                Action::SelectEdge {
                    last: false,
                    extend: true,
                },
            ),
        ];
        for (key, modifiers, action) in cases {
            assert_eq!(action_for_key(&key, modifiers), Some(action), "{key:?}");
        }
        assert_eq!(action_for_key(&named(Named::F10), none), None);
        assert_eq!(
            action_for_key(&named(Named::ArrowDown), Modifiers::CTRL),
            None
        );
        for bindable in &crate::shortcuts::BINDABLES {
            for shortcut in bindable.defaults {
                let mut modifiers = Modifiers::default();
                modifiers.set(Modifiers::CTRL, shortcut.ctrl);
                modifiers.set(Modifiers::SHIFT, shortcut.shift);
                modifiers.set(Modifiers::ALT, shortcut.alt);
                let key = match shortcut.key {
                    crate::shortcuts::KeyCode::Character(character) => {
                        Key::Character(character.to_string().as_str().into())
                    }
                    crate::shortcuts::KeyCode::Named(named) => Key::Named(named),
                };
                assert_eq!(
                    action_for_key(&key, modifiers).as_ref(),
                    Some(&bindable.action),
                    "{shortcut}"
                );
            }
        }
    }

    #[test]
    fn dialogs_and_palettes_take_escape_first() {
        let mut app = app();
        let _ = app.handle_key(&character("k"), Modifiers::CTRL, false);
        assert!(app.palette.is_some());
        let _ = app.handle_key(&Key::Named(Named::Escape), Modifiers::default(), true);
        assert!(app.palette.is_none());

        let _ = app.update(Message::Tab(1, TabMessage::NewFolder));
        assert!(app.dialog.is_some());
        let _ = app.handle_key(&Key::Named(Named::Escape), Modifiers::default(), true);
        assert!(app.dialog.is_none());

        app.page = Page::Settings;
        let _ = app.handle_key(&Key::Named(Named::Escape), Modifiers::default(), false);
        assert_eq!(app.page, Page::Browser);
    }

    // Selection

    #[test]
    fn arrows_move_and_extend_the_selection() {
        let mut app = app();
        let _ = app.run_action(Action::MoveSelection {
            delta: 1,
            extend: false,
        });
        assert_eq!(app.panes[0].tabs[0].selection, [0]);
        let _ = app.run_action(Action::MoveSelection {
            delta: 1,
            extend: false,
        });
        let _ = app.run_action(Action::MoveSelection {
            delta: 2,
            extend: true,
        });
        assert_eq!(app.panes[0].tabs[0].selection, [1, 2, 3]);
        let _ = app.run_action(Action::MoveSelection {
            delta: -3,
            extend: true,
        });
        assert_eq!(app.panes[0].tabs[0].selection, [0, 1]);
        let _ = app.run_action(Action::SelectEdge {
            last: true,
            extend: false,
        });
        assert_eq!(app.panes[0].tabs[0].selection, [4]);
        let _ = app.run_action(Action::SelectAll);
        assert_eq!(app.panes[0].tabs[0].selection, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn tabs_cycle_in_both_directions() {
        let mut app = app();
        let _ = app.open_local_tab(0, None);
        let _ = app.open_local_tab(0, None);
        assert_eq!(app.panes[0].active, 2);
        let _ = app.run_action(Action::NextTab);
        assert_eq!(app.panes[0].active, 0);
        let _ = app.run_action(Action::PreviousTab);
        assert_eq!(app.panes[0].active, 2);
    }

    // Palette

    #[test]
    fn fuzzy_matching_prefers_word_starts_and_runs() {
        assert!(fuzzy_score("nt", "New tab").is_some());
        assert!(fuzzy_score("xyz", "New tab").is_none());
        assert_eq!(fuzzy_score("", "Anything"), Some(0));
        let word_start = fuzzy_score("ren", "Rename").expect("no match");
        let scattered = fuzzy_score("ren", "Refresh listing now").expect("no match");
        assert!(word_start > scattered, "{word_start} {scattered}");
        assert!(fuzzy_score("NEW", "new folder").is_some());
    }

    #[test]
    fn palette_filters_runs_and_lists_sites() {
        let mut app = app();
        app.strings = crate::i18n::load("en");
        let mut site = hoplix_core::Site::new("Backup server");
        site.host = "backup.example".to_string();
        app.sites.upsert(site);
        let _ = app.open_palette();
        let all = app.palette_items();
        assert!(all.len() <= MAX_PALETTE_ITEMS);
        assert_eq!(all[0].shortcut, None);

        let _ = app.update(Message::PaletteQuery("backup".to_string()));
        let items = app.palette_items();
        assert!(matches!(items[0].action, Action::ConnectSite(_)));

        let _ = app.update(Message::PaletteQuery("settings".to_string()));
        let _ = app.update(Message::PaletteMove(5));
        let _ = app.update(Message::PaletteMove(-9));
        let _ = app.update(Message::PaletteSubmitted);
        assert!(app.palette.is_none());
        assert_eq!(app.page, Page::Settings);
    }

    #[test]
    fn palette_offers_every_bindable_action_with_its_shortcut() {
        let mut app = app();
        app.strings = crate::i18n::load("en");
        app.panes.push(Pane::default());
        let _ = app.open_local_tab(1, None);
        app.panes[1].tabs[0].path = "/other".to_string();
        let tab = &mut app.panes[0].tabs[0];
        tab.selection = vec![0];
        tab.origin = TabOrigin::Site("demo".to_string());
        app.focused_pane = 0;
        let _ = app.open_palette();
        for bindable in &shortcuts::BINDABLES {
            if bindable.action == Action::CommandPalette {
                continue;
            }
            let label = app.strings.get(bindable.label).to_string();
            let _ = app.update(Message::PaletteQuery(label.clone()));
            let item = app
                .palette_items()
                .into_iter()
                .find(|item| item.action == bindable.action)
                .unwrap_or_else(|| panic!("{label} is missing in the palette"));
            assert_eq!(item.label, label);
            assert_eq!(
                item.shortcut,
                app.shortcut_text(&bindable.action),
                "{label}"
            );
        }
    }

    #[test]
    fn palette_finds_multi_word_queries_in_both_languages() {
        let cases = [
            ("en", "rename multiple", Action::BatchRename),
            ("de", "mehrere umbenennen", Action::BatchRename),
            ("de", "ordner aktuell", Action::WatchFolder),
            ("en", "edit site", Action::EditSite("demo".to_string())),
            (
                "de",
                "server bearbeiten",
                Action::EditSite("demo".to_string()),
            ),
        ];
        for (language, query, expected) in cases {
            let mut app = app();
            app.strings = crate::i18n::load(language);
            let mut site = hoplix_core::Site::new("Demo");
            site.id = "demo".to_string();
            site.host = "files.example.test".to_string();
            app.sites.upsert(site);
            app.panes[0].tabs[0].selection = vec![0, 1];
            let _ = app.open_palette();
            let _ = app.update(Message::PaletteQuery(query.to_string()));
            let items = app.palette_items();
            assert!(
                items.iter().any(|item| item.action == expected),
                "{language} {query:?}: {:?}",
                items.iter().map(|item| &item.label).collect::<Vec<_>>()
            );
            let _ = app.update(Message::PaletteSubmitted);
            assert!(app.palette.is_none());
            if expected == Action::BatchRename {
                assert!(
                    matches!(app.dialog, Some(crate::app::Dialog::BatchRename(_))),
                    "{language} {query:?}"
                );
            }
        }
    }

    #[test]
    fn palette_hides_actions_without_context() {
        let mut app = app();
        app.strings = crate::i18n::load("en");
        let _ = app.open_palette();
        for hidden in [
            Action::Open,
            Action::ContextMenu,
            Action::CopyToOtherSide,
            Action::EditCurrentSite,
            Action::CommandPalette,
        ] {
            let label = shortcuts::bindable_for(&hidden).map_or("", |bindable| bindable.label);
            let _ = app.update(Message::PaletteQuery(app.strings.get(label).to_string()));
            assert!(
                app.palette_items().iter().all(|item| item.action != hidden),
                "{hidden:?}"
            );
        }
    }

    #[test]
    fn toggles_switch_theme_and_layout() {
        let mut app = app();
        app.system_mode = Mode::Light;
        let _ = app.run_action(Action::ToggleTheme);
        assert_eq!(app.settings.theme, ThemePreference::Dark);
        assert_eq!(app.effective_mode(), Mode::Dark);
    }
}
