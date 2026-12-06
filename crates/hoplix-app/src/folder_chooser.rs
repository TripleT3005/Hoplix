use std::sync::Arc;

use hoplix_core::{Entry, Error, compare_names, is_safe_name};
use iced::Task;

use crate::app::{Dialog, Hoplix, Message};
use crate::format::clean_path;
use crate::site_form::SiteField;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooserTarget {
    SiteLocalPath,
    KeyFolder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChooserState {
    Loading,
    Ready,
    Failed(Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderChooser {
    pub target: ChooserTarget,
    pub path: String,
    pub path_input: String,
    pub folders: Vec<String>,
    pub state: ChooserState,
    request: u64,
}

#[derive(Debug, Clone)]
pub enum ChooserMessage {
    HomeResolved(Result<String, Error>),
    Listed(u64, String, Result<Vec<Entry>, Error>),
    Open(String),
    Up,
    PathEdited(String),
    PathSubmitted,
}

// Chooser

impl FolderChooser {
    pub fn new(target: ChooserTarget) -> Self {
        Self {
            target,
            path: String::new(),
            path_input: String::new(),
            folders: Vec::new(),
            state: ChooserState::Loading,
            request: 0,
        }
    }

    pub fn shows_drives(&self) -> bool {
        self.path.is_empty() && self.state == ChooserState::Ready
    }

    pub fn can_confirm(&self) -> bool {
        !self.path.is_empty() && self.state == ChooserState::Ready
    }

    fn start(&mut self, path: &str) -> u64 {
        self.request += 1;
        self.state = ChooserState::Loading;
        self.path_input = path.to_string();
        self.request
    }

    fn finish(&mut self, request: u64, path: String, result: Result<Vec<Entry>, Error>) {
        if request != self.request {
            return;
        }
        match result {
            Ok(entries) => {
                let mut folders: Vec<String> = entries
                    .into_iter()
                    .filter(|entry| entry.is_directory() && is_safe_name(&entry.name))
                    .map(|entry| entry.name)
                    .collect();
                folders.sort_by(|a, b| compare_names(a, b));
                self.folders = folders;
                self.path_input.clone_from(&path);
                self.path = path;
                self.state = ChooserState::Ready;
            }
            Err(error) => {
                self.folders.clear();
                self.path = path;
                self.state = ChooserState::Failed(error);
            }
        }
    }

    fn show_drives(&mut self) {
        self.request += 1;
        self.path.clear();
        self.path_input.clear();
        self.folders = drives();
        self.state = ChooserState::Ready;
    }
}

// Messages

impl Hoplix {
    pub(crate) fn open_folder_chooser(
        &mut self,
        target: ChooserTarget,
        start: Option<String>,
    ) -> Task<Message> {
        self.dialog = Some(Dialog::FolderChooser(Box::new(FolderChooser::new(target))));
        match start.filter(|path| !path.trim().is_empty()) {
            Some(path) => self.list_chooser(clean_path(&path).to_string()),
            None => {
                let local = Arc::clone(&self.services.local);
                Task::perform(async move { local.home().await }, |result| {
                    Message::FolderChooser(ChooserMessage::HomeResolved(result))
                })
            }
        }
    }

    pub(crate) fn update_folder_chooser(&mut self, message: ChooserMessage) -> Task<Message> {
        let local = Arc::clone(&self.services.local);
        let Some(Dialog::FolderChooser(chooser)) = &mut self.dialog else {
            return Task::none();
        };
        match message {
            ChooserMessage::HomeResolved(result) => {
                let home = result.unwrap_or_else(|_| fallback_root().to_string());
                return self.list_chooser(home);
            }
            ChooserMessage::Listed(request, path, result) => chooser.finish(request, path, result),
            ChooserMessage::Open(name) => {
                let path = if chooser.path.is_empty() {
                    name
                } else {
                    local.join(&chooser.path, &name)
                };
                return self.list_chooser(path);
            }
            ChooserMessage::Up => {
                if chooser.path.is_empty() {
                    return Task::none();
                }
                match local.parent(&chooser.path) {
                    Some(parent) => return self.list_chooser(parent),
                    None if cfg!(windows) => chooser.show_drives(),
                    None => {}
                }
            }
            ChooserMessage::PathEdited(text) => chooser.path_input = text,
            ChooserMessage::PathSubmitted => {
                let path = clean_path(&chooser.path_input).to_string();
                if path.is_empty() {
                    if cfg!(windows) {
                        chooser.show_drives();
                    }
                    return Task::none();
                }
                return self.list_chooser(path);
            }
        }
        Task::none()
    }

    pub(crate) fn confirm_folder_chooser(&mut self, chooser: &FolderChooser) -> Task<Message> {
        self.dialog = None;
        match chooser.target {
            ChooserTarget::SiteLocalPath => {
                if let Some(form) = &mut self.site_form {
                    form.apply(SiteField::LocalPath(chooser.path.clone()));
                }
            }
            ChooserTarget::KeyFolder => self.return_from_key_folder(Some(chooser.path.clone())),
        }
        Task::none()
    }

    fn list_chooser(&mut self, path: String) -> Task<Message> {
        let local = Arc::clone(&self.services.local);
        let Some(Dialog::FolderChooser(chooser)) = &mut self.dialog else {
            return Task::none();
        };
        let request = chooser.start(&path);
        Task::perform(
            async move {
                let result = local.list(&path).await;
                (path, result)
            },
            move |(path, result)| {
                Message::FolderChooser(ChooserMessage::Listed(request, path, result))
            },
        )
    }
}

// Drives

fn fallback_root() -> &'static str {
    if cfg!(windows) { "C:\\" } else { "/" }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn drives() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|index| mask & (1 << index) != 0)
        .map(|index| format!("{}:\\", char::from(b'A' + index)))
        .collect()
}

#[cfg(not(windows))]
fn drives() -> Vec<String> {
    vec!["/".to_string()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoplix_core::EntryKind;

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            name: name.to_string(),
            kind,
            size: None,
            modified: None,
            is_link: false,
            permissions: None,
            owner: None,
        }
    }

    #[test]
    fn only_folders_are_listed_in_name_order() {
        let mut chooser = FolderChooser::new(ChooserTarget::SiteLocalPath);
        let request = chooser.start("/data");
        assert!(!chooser.can_confirm());
        chooser.finish(
            request,
            "/data".to_string(),
            Ok(vec![
                entry("b", EntryKind::Directory),
                entry("a.txt", EntryKind::File),
                entry("A", EntryKind::Directory),
            ]),
        );
        assert_eq!(chooser.folders, ["A", "b"]);
        assert!(chooser.can_confirm());
        chooser.finish(request - 1, "/old".to_string(), Ok(Vec::new()));
        assert_eq!(chooser.path, "/data");
    }

    #[test]
    fn drives_are_listed_at_the_top() {
        let mut chooser = FolderChooser::new(ChooserTarget::SiteLocalPath);
        chooser.show_drives();
        assert!(chooser.shows_drives());
        assert!(!chooser.can_confirm());
        assert!(!chooser.folders.is_empty());
    }
}
