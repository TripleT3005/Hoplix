use std::sync::Arc;

use hoplix_core::{
    Error, FolderSize, PermissionChange, Properties, folder_size, mode_text, parse_mode,
    set_permissions_with,
};
use iced::Task;

use crate::app::{Dialog, Hoplix, Message, TabId};

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    Loading,
    Ready(Box<Properties>),
    Failed(Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Idle,
    Counting,
    Done(FolderSize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertiesDialog {
    pub tab: TabId,
    pub path: String,
    pub name: String,
    pub remote: bool,
    pub can_change: bool,
    pub loaded: Loaded,
    pub size: SizeState,
    pub mode: String,
    pub recursive: bool,
    pub files: bool,
    pub folders: bool,
    pub applying: bool,
    pub generation: u64,
    pub error: Option<Error>,
}

#[derive(Debug, Clone)]
pub enum PropertiesMessage {
    Open,
    Loaded(String, Result<Properties, Error>),
    CountSize,
    CancelSize,
    Counted(String, FolderSize),
    Mode(String),
    Bit(u32, bool),
    Recursive(bool),
    Files(bool),
    Folders(bool),
    Applied(u64, Result<usize, Error>),
}

// Dialog

impl PropertiesDialog {
    pub fn properties(&self) -> Option<&Properties> {
        match &self.loaded {
            Loaded::Ready(properties) => Some(properties),
            _ => None,
        }
    }

    pub fn is_directory(&self) -> bool {
        self.properties()
            .is_some_and(|properties| properties.entry.is_directory())
    }

    pub fn shows_permissions(&self) -> bool {
        self.properties()
            .is_some_and(|properties| properties.permissions.is_some() || self.can_change)
            && self
                .properties()
                .is_some_and(|properties| properties.attributes.is_none())
    }

    pub fn edited_mode(&self) -> Option<u32> {
        parse_mode(&self.mode)
    }

    pub fn has_changes(&self) -> bool {
        let original = self
            .properties()
            .and_then(|properties| properties.permissions);
        match self.edited_mode() {
            Some(mode) => Some(mode) != original || (self.recursive && self.is_directory()),
            None => false,
        }
    }

    pub fn can_confirm(&self) -> bool {
        if self.applying {
            return false;
        }
        if !self.can_change || !self.shows_permissions() {
            return true;
        }
        self.edited_mode().is_some()
    }

    pub fn change(&self) -> Option<PermissionChange> {
        let recursive = self.recursive && self.is_directory();
        Some(PermissionChange {
            mode: self.edited_mode()?,
            recursive,
            files: !recursive || self.files,
            folders: !recursive || self.folders,
        })
    }

    fn set_bit(&mut self, bit: u32, on: bool) {
        let current = self
            .edited_mode()
            .or_else(|| {
                self.properties()
                    .and_then(|properties| properties.permissions)
            })
            .unwrap_or(0);
        let mode = if on { current | bit } else { current & !bit };
        self.mode = mode_text(mode);
    }
}

// Messages

impl Hoplix {
    pub(crate) fn update_properties(&mut self, message: PropertiesMessage) -> Task<Message> {
        if let PropertiesMessage::Open = message {
            return self.open_properties();
        }
        let Some(Dialog::Properties(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let tab = dialog.tab;
        match message {
            PropertiesMessage::Open => {}
            PropertiesMessage::Loaded(path, result) => {
                if path != dialog.path {
                    return Task::none();
                }
                match result {
                    Ok(properties) => {
                        dialog.mode = properties.permissions.map(mode_text).unwrap_or_default();
                        dialog.loaded = Loaded::Ready(Box::new(properties));
                    }
                    Err(error) => dialog.loaded = Loaded::Failed(error),
                }
            }
            PropertiesMessage::CountSize => {
                let path = dialog.path.clone();
                let Some(file_system) = self.tab_by_id(tab).map(|tab| Arc::clone(&tab.file_system))
                else {
                    return Task::none();
                };
                if let Some(Dialog::Properties(dialog)) = &mut self.dialog {
                    dialog.size = SizeState::Counting;
                }
                let counted = path.clone();
                let (task, handle) = Task::perform(
                    async move { folder_size(file_system, &path).await },
                    move |size| Message::Properties(PropertiesMessage::Counted(counted, size)),
                )
                .abortable();
                self.stop_properties_task();
                self.properties_task = Some(handle);
                return task;
            }
            PropertiesMessage::CancelSize => {
                dialog.size = SizeState::Idle;
                self.stop_properties_task();
            }
            PropertiesMessage::Counted(path, size) => {
                if path == dialog.path {
                    dialog.size = SizeState::Done(size);
                    self.properties_task = None;
                }
            }
            PropertiesMessage::Mode(mode) => {
                dialog.mode = mode;
                dialog.error = None;
            }
            PropertiesMessage::Bit(bit, on) => {
                dialog.set_bit(bit, on);
                dialog.error = None;
            }
            PropertiesMessage::Recursive(value) => dialog.recursive = value,
            PropertiesMessage::Files(value) => dialog.files = value,
            PropertiesMessage::Folders(value) => dialog.folders = value,
            PropertiesMessage::Applied(generation, result) => {
                // A dialog closed while applying may be followed by a new one, also for the same
                // path, which must not take the result of the earlier change.
                if generation != dialog.generation || !dialog.applying {
                    return Task::none();
                }
                dialog.applying = false;
                match result {
                    Ok(_) => {
                        self.dialog = None;
                        self.stop_properties_task();
                        return self.refresh(tab);
                    }
                    Err(error) => dialog.error = Some(error),
                }
            }
        }
        Task::none()
    }

    fn open_properties(&mut self) -> Task<Message> {
        let Some(tab) = self.focused_tab().filter(|tab| tab.is_open()) else {
            return Task::none();
        };
        let path = match tab.selected_entry() {
            Some(entry) => tab.file_system.join(&tab.path, &entry.name),
            None if tab.selection.is_empty() => tab.path.clone(),
            None => return Task::none(),
        };
        let file_system = Arc::clone(&tab.file_system);
        self.dialog = Some(Dialog::Properties(Box::new(PropertiesDialog {
            tab: tab.id,
            name: file_system.file_name(&path).to_string(),
            path: path.clone(),
            remote: file_system.is_remote(),
            can_change: file_system.can_set_permissions(),
            loaded: Loaded::Loading,
            size: SizeState::Idle,
            mode: String::new(),
            recursive: false,
            files: true,
            folders: true,
            applying: false,
            generation: 0,
            error: None,
        })));
        Task::perform(
            async move {
                let result = file_system.properties(&path).await;
                (path, result)
            },
            |(path, result)| Message::Properties(PropertiesMessage::Loaded(path, result)),
        )
    }

    pub(crate) fn confirm_properties(&mut self) -> Task<Message> {
        let Some(Dialog::Properties(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let change = dialog
            .change()
            .filter(|_| dialog.can_change && dialog.has_changes());
        let Some(change) = change else {
            self.dialog = None;
            self.stop_properties_task();
            return Task::none();
        };
        let path = dialog.path.clone();
        let tab = dialog.tab;
        let Some(file_system) = self.tab_by_id(tab).map(|tab| Arc::clone(&tab.file_system)) else {
            return Task::none();
        };
        self.properties_generation += 1;
        let generation = self.properties_generation;
        if let Some(Dialog::Properties(dialog)) = &mut self.dialog {
            dialog.applying = true;
            dialog.generation = generation;
            dialog.error = None;
        }
        Task::perform(
            async move { set_permissions_with(file_system, &path, change).await },
            move |result| Message::Properties(PropertiesMessage::Applied(generation, result)),
        )
    }

    pub(crate) fn stop_properties_task(&mut self) {
        if let Some(handle) = self.properties_task.take() {
            handle.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn app_with_dialog() -> Hoplix {
        let mut app = Hoplix::with_settings(Settings::default(), None);
        app.dialog = Some(Dialog::Properties(Box::new(PropertiesDialog {
            tab: 99,
            path: "folder".to_string(),
            name: "folder".to_string(),
            remote: false,
            can_change: false,
            loaded: Loaded::Loading,
            size: SizeState::Idle,
            mode: String::new(),
            recursive: false,
            files: true,
            folders: true,
            applying: false,
            generation: 0,
            error: None,
        })));
        app
    }

    fn size(app: &Hoplix) -> Option<SizeState> {
        match &app.dialog {
            Some(Dialog::Properties(dialog)) => Some(dialog.size),
            _ => None,
        }
    }

    #[test]
    fn counting_without_the_tab_does_not_stick() {
        let mut app = app_with_dialog();
        let _ = app.update_properties(PropertiesMessage::CountSize);
        assert_eq!(size(&app), Some(SizeState::Idle));
    }

    #[test]
    fn applying_without_the_tab_does_not_stick() {
        let mut app = app_with_dialog();
        if let Some(Dialog::Properties(dialog)) = &mut app.dialog {
            dialog.can_change = true;
            dialog.mode = "755".to_string();
        }
        let _ = app.confirm_properties();
        assert!(matches!(
            &app.dialog,
            Some(Dialog::Properties(dialog)) if !dialog.applying
        ));
    }

    #[test]
    fn results_for_another_path_keep_the_running_count() {
        let mut app = app_with_dialog();
        let (_, handle) = Task::<Message>::none().abortable();
        app.properties_task = Some(handle);
        let _ = app.update_properties(PropertiesMessage::Counted(
            "other".to_string(),
            FolderSize::default(),
        ));
        assert!(app.properties_task.is_some());
        assert_eq!(size(&app), Some(SizeState::Idle));
        let _ = app.update_properties(PropertiesMessage::Counted(
            "folder".to_string(),
            FolderSize::default(),
        ));
        assert!(app.properties_task.is_none());
        assert_eq!(size(&app), Some(SizeState::Done(FolderSize::default())));
    }

    #[test]
    fn late_results_of_an_earlier_change_keep_the_dialog() {
        let mut app = app_with_dialog();
        let error = Error::new(hoplix_core::ErrorKind::PermissionDenied, "");
        let _ = app.update_properties(PropertiesMessage::Applied(1, Ok(1)));
        let _ = app.update_properties(PropertiesMessage::Applied(0, Err(error.clone())));
        assert!(matches!(
            &app.dialog,
            Some(Dialog::Properties(dialog)) if dialog.error.is_none()
        ));

        // The first dialog for this path started change 1 and was closed; this one runs change 2.
        if let Some(Dialog::Properties(dialog)) = &mut app.dialog {
            dialog.applying = true;
            dialog.generation = 2;
        }
        let _ = app.update_properties(PropertiesMessage::Applied(1, Ok(1)));
        assert!(matches!(
            &app.dialog,
            Some(Dialog::Properties(dialog)) if dialog.applying
        ));
        let _ = app.update_properties(PropertiesMessage::Applied(2, Err(error.clone())));
        assert!(matches!(
            &app.dialog,
            Some(Dialog::Properties(dialog)) if dialog.error == Some(error) && !dialog.applying
        ));
    }
}
