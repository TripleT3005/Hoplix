use iced::Task;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

use crate::app::{Hoplix, Message, Page};
use crate::shortcuts::{BINDABLES, Bindable, MAX_BINDINGS, Rejection, Shortcut, bindable_by_id};

// Constants

pub const SEARCH_INPUT: &str = "shortcut-search";

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    pub id: &'static str,
    pub adding: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conflict {
    pub capture: Capture,
    pub shortcut: Shortcut,
    pub owner: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub id: &'static str,
    pub shortcut: Shortcut,
    pub reason: Rejection,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShortcutEditor {
    pub query: String,
    pub capture: Option<Capture>,
    pub conflict: Option<Conflict>,
    pub refusal: Option<Refusal>,
}

#[derive(Debug, Clone)]
pub enum ShortcutMessage {
    Query(String),
    Change(&'static str),
    Add(&'static str),
    Reset(&'static str),
    ResetAll,
    Replace,
    KeepExisting,
    Cancel,
}

// State

impl ShortcutEditor {
    pub fn matches(&self, app: &Hoplix, bindable: &Bindable) -> bool {
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        app.strings
            .get(bindable.label)
            .to_lowercase()
            .contains(&query)
            || app
                .settings
                .shortcuts
                .bindings(bindable)
                .iter()
                .any(|shortcut| {
                    shortcut
                        .display(&app.strings)
                        .to_lowercase()
                        .contains(&query)
                })
    }

    pub fn visible<'a>(&'a self, app: &'a Hoplix) -> impl Iterator<Item = &'static Bindable> + 'a {
        BINDABLES
            .iter()
            .filter(move |bindable| self.matches(app, bindable))
    }

    fn stop(&mut self) {
        self.capture = None;
        self.conflict = None;
        self.refusal = None;
    }
}

// Update

impl Hoplix {
    pub(crate) fn update_shortcuts(&mut self, message: ShortcutMessage) -> Task<Message> {
        let editor = &mut self.shortcut_editor;
        match message {
            ShortcutMessage::Query(query) => editor.query = query,
            ShortcutMessage::Change(id) | ShortcutMessage::Add(id) => {
                let adding = matches!(message, ShortcutMessage::Add(_));
                editor.stop();
                editor.capture = Some(Capture { id, adding });
            }
            ShortcutMessage::Reset(id) => {
                editor.stop();
                if let Some(bindable) = bindable_by_id(id) {
                    self.settings.shortcuts.reset(bindable);
                    self.save_settings();
                }
            }
            ShortcutMessage::ResetAll => {
                editor.stop();
                self.settings.shortcuts.reset_all();
                self.save_settings();
            }
            ShortcutMessage::Replace => {
                if let Some(conflict) = editor.conflict.take() {
                    editor.stop();
                    self.apply_shortcut(conflict.capture, conflict.shortcut);
                }
            }
            ShortcutMessage::KeepExisting | ShortcutMessage::Cancel => editor.stop(),
        }
        Task::none()
    }

    pub(crate) fn capture_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if self.shortcut_editor.conflict.is_some()
            && matches!(key, Key::Named(Named::Escape))
            && self.page == Page::Settings
            && self.dialog.is_none()
            && self.palette.is_none()
            && self.menu.is_none()
        {
            self.shortcut_editor.stop();
            return Some(Task::none());
        }
        let capture = self.shortcut_editor.capture?;
        if self.page != Page::Settings || self.dialog.is_some() {
            self.shortcut_editor.stop();
            return None;
        }
        let bindable = bindable_by_id(capture.id)?;
        let plain = modifiers.is_empty();
        match key {
            Key::Named(Named::Escape) => self.shortcut_editor.stop(),
            Key::Named(Named::Backspace | Named::Delete) if plain => {
                self.shortcut_editor.stop();
                if !capture.adding {
                    self.settings.shortcuts.assign(bindable, Vec::new());
                    self.save_settings();
                }
            }
            Key::Named(Named::Shift | Named::Control | Named::Alt | Named::Super) => {}
            _ => {
                let Some(shortcut) = Shortcut::from_key(key, modifiers) else {
                    return Some(Task::none());
                };
                if let Err(reason) = shortcut.check(bindable) {
                    self.shortcut_editor.refusal = Some(Refusal {
                        id: bindable.id,
                        shortcut,
                        reason,
                    });
                    return Some(Task::none());
                }
                let owner = self
                    .settings
                    .shortcuts
                    .owner(&shortcut)
                    .filter(|owner| owner.id != bindable.id);
                self.shortcut_editor.stop();
                match owner {
                    Some(owner) => {
                        self.shortcut_editor.conflict = Some(Conflict {
                            capture,
                            shortcut,
                            owner: owner.id,
                        });
                    }
                    None => self.apply_shortcut(capture, shortcut),
                }
            }
        }
        Some(Task::none())
    }

    fn apply_shortcut(&mut self, capture: Capture, shortcut: Shortcut) {
        let Some(bindable) = bindable_by_id(capture.id) else {
            return;
        };
        let mut shortcuts = if capture.adding {
            self.settings.shortcuts.bindings(bindable).to_vec()
        } else {
            Vec::new()
        };
        if !shortcuts.contains(&shortcut) {
            shortcuts.push(shortcut);
        }
        if shortcuts.len() > MAX_BINDINGS {
            shortcuts.remove(0);
        }
        self.settings.shortcuts.assign(bindable, shortcuts);
        self.save_settings();
    }
}
