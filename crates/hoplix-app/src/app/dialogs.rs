use std::sync::Arc;

use iced::Task;

use super::{Dialog, Hoplix, LoadState, Message, Operation};
use crate::transfers::default_decision;

impl Hoplix {
    // Dialogs

    pub(super) fn confirm_dialog(&mut self) -> Task<Message> {
        let Some(dialog) = self.dialog.clone().filter(Dialog::can_confirm) else {
            return Task::none();
        };
        match dialog {
            Dialog::HostKey { .. } => return self.answer_host_key(Some(false)),
            Dialog::Prompt(_) => return self.answer_prompt(true),
            Dialog::Conflict { conflict, .. } => {
                return self.answer_conflict(default_decision(&conflict));
            }
            Dialog::Sync(_) => return self.start_sync(),
            Dialog::Watch(_) => return self.start_watch(),
            Dialog::BatchRename(_) => return self.confirm_batch_rename(),
            Dialog::Update { url, .. } => {
                self.dialog = None;
                self.open_release_page(&url);
                return Task::none();
            }
            Dialog::ExportSites(_) | Dialog::ImportSites(_) => {
                return self.confirm_exchange_dialog();
            }
            Dialog::Search(search) => {
                self.dialog = None;
                return self.start_search(&search);
            }
            Dialog::Properties(_) => return self.confirm_properties(),
            Dialog::PendingEdits { .. } => return self.upload_and_close(),
            Dialog::FolderChooser(chooser) => return self.confirm_folder_chooser(&chooser),
            Dialog::KeyGen(_) | Dialog::CopyId(_) => return self.confirm_key_dialog(),
            Dialog::Bookmarks(bookmarks) => {
                self.dialog = None;
                self.confirm_bookmarks(&bookmarks);
                return Task::none();
            }
            Dialog::NewSiteFolder { .. }
            | Dialog::DeleteSite { .. }
            | Dialog::DeleteSiteFolder { .. }
            | Dialog::MasterPassword { .. } => return self.confirm_site_dialog(dialog),
            Dialog::NewFolder { .. } | Dialog::Rename { .. } | Dialog::Delete { .. } => {}
        }
        self.dialog = None;
        let (id, directory, operation) = match dialog {
            Dialog::NewFolder {
                tab,
                directory,
                name,
            } => (tab, directory, Operation::CreateDirectory(name)),
            Dialog::Rename {
                tab,
                directory,
                original,
                name,
            } => (tab, directory, Operation::Rename(original, name)),
            Dialog::Delete {
                tab,
                directory,
                names,
                ..
            } => (tab, directory, Operation::Delete(names)),
            _ => return Task::none(),
        };
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        let file_system = Arc::clone(&tab.file_system);
        tab.state = LoadState::Loading;
        Task::perform(
            async move { operation.run(file_system.as_ref(), &directory).await },
            move |result| Message::OperationFinished(id, result),
        )
    }
}
