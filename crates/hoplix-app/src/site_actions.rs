use std::io;
use std::path::Path;
use std::sync::Arc;

use hoplix_core::{
    Error, ErrorKind, FileSystem, Location, SITES_FILE, SecretBackend, SecretSlot, Site, SiteList,
    Vault, change_master_password, create_vault_from_keyring, jump_secret_name, move_to_keyring,
    proxy_secret_name, secret_name, shown_name, site_id_of, unlock_vault,
};
use iced::Task;

use crate::app::{Dialog, Hoplix, MasterMode, Message, Page, Pane, SiteSelection, Tab};
use crate::folder_chooser::ChooserTarget;
use crate::secret_text::SecretText;
use crate::session::TabOrigin;
use crate::site_exchange::ExportDialog;
use crate::site_form::SiteForm;
use crate::ui;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    Connect {
        site: String,
        names: Vec<String>,
        store: Vec<(String, SecretText)>,
    },
    StoreSecrets(Vec<(String, SecretText)>),
    Export(Box<ExportDialog>),
    SwitchToKeyring,
    ChangePassword,
}

struct SecretUse {
    save: bool,
    secret: String,
    from_store: bool,
}

// Messages

impl Hoplix {
    pub(crate) fn update_sites(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SiteSelected(selection) => {
                self.site_form = match &selection {
                    SiteSelection::Site(id) => self.edit_site_form(id),
                    SiteSelection::Folder(_) => None,
                };
                self.site_selection = Some(selection);
            }
            Message::SiteNew => {
                let mut site = Site::new(self.strings.get("sites.new_name"));
                site.folder = self.selected_folder();
                self.site_form = Some(self.with_groups(SiteForm::create(&site)));
                self.site_selection = None;
            }
            Message::SiteFolderNew => {
                self.dialog = Some(Dialog::NewSiteFolder {
                    parent: self.selected_folder(),
                    name: String::new(),
                });
                return ui::focus_input();
            }
            Message::SiteDuplicate => {
                if let Some(SiteSelection::Site(id)) = &self.site_selection
                    && let Some(original) = self.sites.get(id)
                {
                    let name = self
                        .strings
                        .format("sites.copy_name", &[("name", &original.name)]);
                    if let Some(copy) = self.sites.duplicate(&id.clone(), &name) {
                        self.save_sites();
                        self.site_form = Some(self.with_groups(SiteForm::edit(&copy)));
                        self.site_selection = Some(SiteSelection::Site(copy.id));
                    }
                }
            }
            Message::SiteDelete => {
                self.dialog = match &self.site_selection {
                    Some(SiteSelection::Site(id)) => {
                        self.sites.get(id).map(|site| Dialog::DeleteSite {
                            id: site.id.clone(),
                            name: site.name.clone(),
                        })
                    }
                    Some(SiteSelection::Folder(folder)) => Some(Dialog::DeleteSiteFolder {
                        folder: folder.clone(),
                        sites: self
                            .sites
                            .sites
                            .iter()
                            .filter(|site| {
                                site.folder == *folder
                                    || site.folder.starts_with(&format!("{folder}/"))
                            })
                            .count(),
                    }),
                    None => None,
                };
            }
            Message::SiteField(field) => {
                if let Some(form) = &mut self.site_form {
                    form.apply(field);
                }
            }
            Message::SiteSave { connect } => return self.save_site(connect),
            Message::SiteEditCancelled => {
                self.site_form = match self.site_selection.clone() {
                    Some(SiteSelection::Site(id)) => self.edit_site_form(&id),
                    _ => None,
                };
            }
            Message::SiteChooseLocalPath => {
                let start = self
                    .site_form
                    .as_ref()
                    .map(|form| form.local_path.clone())
                    .filter(|path| !path.trim().is_empty())
                    .or_else(|| self.current_local_folder());
                return self.open_folder_chooser(ChooserTarget::SiteLocalPath, start);
            }
            Message::SiteConnect(id) => return self.connect_site(&id),
            Message::SecretsLoaded(id, result) => return self.finish_secret_load(&id, result),
            Message::SecretStored(name, Err(error)) => self.fail_secret_store(&name, &error),
            Message::SecretDeleted(Err(error)) => self.report_secret_error(&error),
            Message::SecretStored(_, Ok(())) | Message::SecretDeleted(Ok(())) => {
                self.clear_secret_notice();
            }
            Message::ConnectSaveAsSite => {
                let host = self.connect_form.host.trim();
                let name = if host.is_empty() {
                    self.strings.get("sites.new_name").to_string()
                } else {
                    host.to_string()
                };
                let site = Site::new(&name);
                self.site_form =
                    Some(self.with_groups(SiteForm::from_connection(&site, &self.connect_form)));
                self.site_selection = None;
                self.page = Page::Sites;
            }
            Message::SecretBackendSelected(backend) => return self.select_backend(backend),
            Message::ChangeMasterPassword => {
                if self.vault.is_some() {
                    self.open_master_dialog(MasterMode::Change);
                } else if self.vault_file_exists() {
                    self.pending = Some(PendingAction::ChangePassword);
                    self.open_master_dialog(MasterMode::Unlock);
                } else {
                    self.open_master_dialog(MasterMode::Create);
                }
                return ui::focus_input();
            }
            Message::VaultUnlocked(result) => return self.finish_unlock(result),
            Message::VaultCreated(result) => match result {
                Ok(moved) => {
                    self.vault = Some(moved.target);
                    self.secret_backend = SecretBackend::Vault;
                    self.dialog = None;
                    self.remember_portable_keyring(false);
                    let waiting = self.pending_secret_names();
                    let lost: Vec<String> = moved
                        .missing
                        .into_iter()
                        .chain(moved.unreadable.clone())
                        .filter(|name| !waiting.contains(name))
                        .collect();
                    self.forget_saved_flags(&lost);
                    self.notice = Some(if !moved.unreadable.is_empty() {
                        self.strings.format(
                            "secrets.unreadable",
                            &[("count", &moved.unreadable.len().to_string())],
                        )
                    } else if moved.leftovers.is_empty() {
                        self.strings.get("secrets.switched.vault").to_string()
                    } else {
                        self.strings.format(
                            "secrets.leftovers",
                            &[("count", &moved.leftovers.len().to_string())],
                        )
                    });
                    return self.resume_pending();
                }
                Err(error) => self.fail_master_dialog(error),
            },
            Message::VaultChanged(result) => match result {
                Ok(vault) => {
                    self.vault = Some(vault);
                    self.dialog = None;
                    self.notice = Some(self.strings.get("secrets.changed").to_string());
                }
                Err(error) => {
                    self.forget_replaced_vault(&error);
                    self.fail_master_dialog(error);
                }
            },
            Message::KeyringRestored(result) => match result {
                Ok(_) => {
                    self.vault = None;
                    self.secret_backend = SecretBackend::Keyring;
                    self.remember_portable_keyring(true);
                    self.notice = Some(self.strings.get("secrets.switched.keyring").to_string());
                }
                Err(error) => {
                    self.forget_replaced_vault(&error);
                    self.report_secret_error(&error);
                }
            },
            _ => {}
        }
        Task::none()
    }

    // Dialogs

    pub(crate) fn confirm_site_dialog(&mut self, dialog: Dialog) -> Task<Message> {
        match dialog {
            Dialog::NewSiteFolder { parent, name } => {
                self.dialog = None;
                let path = if parent.is_empty() {
                    name
                } else {
                    format!("{parent}/{name}")
                };
                if let Some(folder) = self.sites.add_folder(&path) {
                    self.save_sites();
                    self.site_form = None;
                    self.site_selection = Some(SiteSelection::Folder(folder));
                }
                Task::none()
            }
            Dialog::DeleteSite { id, .. } => {
                self.dialog = None;
                let Some(removed) = self.sites.remove(&id) else {
                    return Task::none();
                };
                self.forget_selection(std::slice::from_ref(&removed.id));
                self.save_sites();
                self.forget_secrets(&[removed])
            }
            Dialog::DeleteSiteFolder { folder, .. } => {
                self.dialog = None;
                let removed = self.sites.remove_folder(&folder);
                let ids: Vec<String> = removed.iter().map(|site| site.id.clone()).collect();
                self.forget_selection(&ids);
                if self.site_selection == Some(SiteSelection::Folder(folder)) {
                    self.site_selection = None;
                }
                self.save_sites();
                self.forget_secrets(&removed)
            }
            Dialog::MasterPassword { mode, password, .. } => {
                self.run_master_dialog(mode, password.into_inner())
            }
            _ => Task::none(),
        }
    }

    pub(crate) fn open_master_dialog(&mut self, mode: MasterMode) {
        self.dialog = Some(Dialog::MasterPassword {
            mode,
            password: SecretText::default(),
            confirm: SecretText::default(),
            error: None,
            busy: false,
        });
    }

    fn fail_master_dialog(&mut self, failure: Error) {
        if let Some(Dialog::MasterPassword {
            error,
            busy,
            password,
            confirm,
            ..
        }) = &mut self.dialog
        {
            *error = Some(failure);
            *busy = false;
            password.clear();
            confirm.clear();
        } else {
            self.report_secret_error(&failure);
        }
    }

    fn run_master_dialog(&mut self, mode: MasterMode, password: String) -> Task<Message> {
        let Some(directory) = self.config_dir.clone() else {
            self.fail_master_dialog(Error::new(ErrorKind::Other, "no configuration folder"));
            return Task::none();
        };
        if let Some(Dialog::MasterPassword { busy, .. }) = &mut self.dialog {
            *busy = true;
        }
        match mode {
            MasterMode::Unlock => {
                Task::perform(unlock_vault(directory, password), Message::VaultUnlocked)
            }
            MasterMode::Create => {
                let names = self.saved_secret_names();
                let keyring = self.services.keyring.clone();
                Task::perform(
                    async move {
                        create_vault_from_keyring(&keyring, directory, password, &names).await
                    },
                    Message::VaultCreated,
                )
            }
            MasterMode::Change => match self.vault.clone() {
                Some(vault) => Task::perform(
                    change_master_password(vault, password),
                    Message::VaultChanged,
                ),
                None => {
                    self.fail_master_dialog(Error::new(ErrorKind::VaultLocked, ""));
                    Task::none()
                }
            },
        }
    }

    fn finish_unlock(&mut self, result: Result<hoplix_core::Vault, Error>) -> Task<Message> {
        let mut vault = match result {
            Ok(vault) => vault,
            Err(error) => {
                self.fail_master_dialog(error);
                return Task::none();
            }
        };
        let all_sites_known = !self.is_unreadable(SITES_FILE)
            && self
                .config_dir
                .clone()
                .is_some_and(|directory| self.adopt_stored_sites(&directory).is_ok());
        let sites = &self.sites;
        if all_sites_known
            && let Err(error) = vault.retain(|name| {
                site_id_of(name).is_some_and(|id| {
                    sites.is_retired(id)
                        || sites.get(id).is_some_and(|site| {
                            site.saved_secret_names().iter().any(|saved| saved == name)
                        })
                })
            })
        {
            self.report_secret_error(&error);
        }
        self.vault = Some(vault);
        self.dialog = None;
        self.resume_pending()
    }

    fn resume_pending(&mut self) -> Task<Message> {
        match self.pending.take() {
            Some(PendingAction::Connect { site, names, store }) => {
                let stored = self.store_queued(store);
                Task::batch([stored, self.load_secrets(&site, names)])
            }
            Some(PendingAction::StoreSecrets(secrets)) => self.store_queued(secrets),
            Some(PendingAction::Export(mut dialog)) => {
                dialog.busy = false;
                self.dialog = Some(Dialog::ExportSites(dialog));
                self.start_export()
            }
            Some(PendingAction::SwitchToKeyring) => self.restore_keyring(),
            Some(PendingAction::ChangePassword) => {
                self.open_master_dialog(MasterMode::Change);
                ui::focus_input()
            }
            None => Task::none(),
        }
    }

    // Backends

    fn select_backend(&mut self, backend: SecretBackend) -> Task<Message> {
        if backend == self.secret_backend {
            return Task::none();
        }
        match backend {
            SecretBackend::Vault => self.open_master_dialog(MasterMode::Create),
            SecretBackend::Keyring => {
                if self.vault.is_some() {
                    return self.restore_keyring();
                }
                if !self.vault_file_exists() {
                    self.secret_backend = SecretBackend::Keyring;
                    self.remember_portable_keyring(true);
                    return Task::none();
                }
                self.pending = Some(PendingAction::SwitchToKeyring);
                self.open_master_dialog(MasterMode::Unlock);
            }
        }
        ui::focus_input()
    }

    pub(crate) fn default_secret_backend(&self) -> SecretBackend {
        self.config_dir
            .as_deref()
            .map_or(SecretBackend::Keyring, |directory| {
                SecretBackend::preferred(
                    directory,
                    self.services.portable,
                    self.settings.portable_keyring,
                )
            })
    }

    pub(crate) fn vault_file_exists(&self) -> bool {
        self.config_dir.as_deref().is_some_and(Vault::exists)
    }

    pub(crate) fn request_vault(&mut self, action: PendingAction) -> Task<Message> {
        self.pending = Some(action);
        self.open_master_dialog(if self.vault_file_exists() {
            MasterMode::Unlock
        } else {
            MasterMode::Create
        });
        ui::focus_input()
    }

    fn remember_portable_keyring(&mut self, keyring: bool) {
        if self.services.portable && self.settings.portable_keyring != keyring {
            self.settings.portable_keyring = keyring;
            self.save_settings();
        }
    }

    fn restore_keyring(&mut self) -> Task<Message> {
        let Some(vault) = self.vault.clone() else {
            return Task::none();
        };
        let keyring = self.services.keyring.clone();
        Task::perform(
            async move { move_to_keyring(vault, &keyring).await },
            Message::KeyringRestored,
        )
    }

    fn saved_secret_names(&self) -> Vec<String> {
        self.sites
            .sites
            .iter()
            .flat_map(Site::saved_secret_names)
            .collect()
    }

    fn pending_secret_names(&self) -> Vec<String> {
        match &self.pending {
            Some(
                PendingAction::StoreSecrets(secrets)
                | PendingAction::Connect { store: secrets, .. },
            ) => secrets.iter().map(|(name, _)| name.clone()).collect(),
            _ => Vec::new(),
        }
    }

    // Secrets

    pub(crate) fn store_secret(&mut self, name: String, secret: Option<String>) -> Task<Message> {
        let keyring = self.services.keyring.clone();
        match self.secret_backend {
            SecretBackend::Keyring => match secret {
                Some(secret) => Task::perform(
                    async move {
                        let result = keyring.set(&name, &secret).await;
                        (name, result)
                    },
                    |(name, result)| Message::SecretStored(name, result),
                ),
                None => Task::perform(
                    async move { keyring.delete(&name).await },
                    Message::SecretDeleted,
                ),
            },
            SecretBackend::Vault => match (&mut self.vault, secret) {
                (Some(vault), Some(secret)) => match vault.set(&name, &secret) {
                    Ok(()) => Task::none(),
                    Err(error) if error.kind() == ErrorKind::VaultLocked => {
                        // Another program or window changed the master password or removed the
                        // vault; asking for the master password again still saves this password.
                        self.vault = None;
                        self.queue_vault_secret(name, secret)
                    }
                    Err(error) => {
                        self.fail_secret_store(&name, &error);
                        Task::none()
                    }
                },
                (Some(vault), None) => {
                    if let Err(error) = vault.delete(&name) {
                        self.forget_replaced_vault(&error);
                        self.report_secret_error(&error);
                    }
                    Task::none()
                }
                (None, None) => Task::none(),
                (None, Some(secret)) => self.queue_vault_secret(name, secret),
            },
        }
    }

    fn queue_vault_secret(&mut self, name: String, secret: String) -> Task<Message> {
        if let Some(
            PendingAction::StoreSecrets(secrets) | PendingAction::Connect { store: secrets, .. },
        ) = &mut self.pending
        {
            secrets.push((name, secret.into()));
            return Task::none();
        }
        self.request_vault(PendingAction::StoreSecrets(vec![(name, secret.into())]))
    }

    fn store_queued(&mut self, secrets: Vec<(String, SecretText)>) -> Task<Message> {
        self.store_secrets(
            secrets
                .into_iter()
                .map(|(name, secret)| (name, secret.into_inner()))
                .collect(),
        )
    }

    fn load_secrets(&mut self, site: &str, names: Vec<String>) -> Task<Message> {
        let id = site.to_string();
        let keyring = self.services.keyring.clone();
        match self.secret_backend {
            SecretBackend::Keyring => Task::perform(
                async move {
                    let mut found = Vec::new();
                    for name in names {
                        let secret = keyring.get(&name).await?;
                        found.push((name, secret.map(SecretText::from)));
                    }
                    Ok(found)
                },
                move |result| Message::SecretsLoaded(id.clone(), result),
            ),
            SecretBackend::Vault => match &self.vault {
                Some(vault) => {
                    let result = names
                        .into_iter()
                        .map(|name| {
                            vault
                                .get(&name)
                                .map(|secret| (name, secret.map(SecretText::from)))
                        })
                        .collect();
                    self.finish_secret_load(&id, result)
                }
                None if !self.vault_file_exists() => {
                    let absent = names.into_iter().map(|name| (name, None)).collect();
                    self.finish_secret_load(&id, Ok(absent))
                }
                None => {
                    // Secrets typed before connecting wait for the same unlock and are
                    // stored before the connection starts.
                    let store = match self.pending.take() {
                        Some(
                            PendingAction::StoreSecrets(secrets)
                            | PendingAction::Connect { store: secrets, .. },
                        ) => secrets,
                        _ => Vec::new(),
                    };
                    self.pending = Some(PendingAction::Connect {
                        site: id,
                        names,
                        store,
                    });
                    self.open_master_dialog(MasterMode::Unlock);
                    ui::focus_input()
                }
            },
        }
    }

    fn finish_secret_load(
        &mut self,
        id: &str,
        result: Result<Vec<(String, Option<SecretText>)>, Error>,
    ) -> Task<Message> {
        if let Ok(secrets) = &result {
            let absent: Vec<String> = secrets
                .iter()
                .filter(|(_, secret)| secret.is_none())
                .map(|(name, _)| name.clone())
                .collect();
            self.forget_saved_flags(&absent);
        }
        if self.connect_form.site.as_deref() != Some(id) {
            return Task::none();
        }
        match result {
            Ok(secrets) => {
                let form = &mut self.connect_form;
                for (name, secret) in secrets {
                    let Some(secret) = secret.map(SecretText::into_inner) else {
                        continue;
                    };
                    match SecretSlot::parse(&name) {
                        Some((_, SecretSlot::Site)) => {
                            form.set_secret(secret);
                            form.secret_from_store = true;
                        }
                        Some((_, SecretSlot::Jump(0))) => {
                            form.jump.set_secret(secret);
                            form.jump.secret_from_store = true;
                        }
                        Some((_, SecretSlot::Proxy)) => {
                            form.proxy.set_secret(secret);
                            form.proxy.secret_from_store = true;
                        }
                        _ => {}
                    }
                }
                self.connect_when_ready()
            }
            Err(error) => {
                self.report_secret_error(&error);
                self.page = Page::Connect;
                Task::none()
            }
        }
    }

    fn connect_when_ready(&mut self) -> Task<Message> {
        if self.connect_form.ready_to_connect() {
            self.connect(None)
        } else {
            self.page = Page::Connect;
            Task::none()
        }
    }

    fn forget_secrets(&mut self, sites: &[Site]) -> Task<Message> {
        let names: Vec<String> = sites.iter().flat_map(Site::saved_secret_names).collect();
        let tasks: Vec<Task<Message>> = names
            .into_iter()
            .map(|name| self.store_secret(name, None))
            .collect();
        Task::batch(tasks)
    }

    /// After another program or window removed the vault or changed its master password, the
    /// unlocked copy can no longer save; the next action asks for the master password again.
    fn forget_replaced_vault(&mut self, error: &Error) {
        if error.kind() == ErrorKind::VaultLocked {
            self.vault = None;
        }
    }

    fn report_secret_error(&mut self, error: &Error) {
        let text = self.secret_notice("secrets.failed", "", error);
        self.show_secret_notice(text);
    }

    fn fail_secret_store(&mut self, name: &str, error: &Error) {
        let changed = self.forget_saved_flags(&[name.to_string()]);
        let text = match changed.first() {
            Some(site) => self.secret_notice("secrets.not_saved", site, error),
            None => self.secret_notice("secrets.failed", "", error),
        };
        self.show_secret_notice(text);
    }

    fn show_secret_notice(&mut self, text: String) {
        self.secret_notice = Some(text.clone());
        self.notice = Some(text);
    }

    fn clear_secret_notice(&mut self) {
        if let Some(text) = self.secret_notice.take()
            && self.notice.as_deref() == Some(text.as_str())
        {
            self.notice = None;
        }
    }

    fn secret_notice(&self, key: &str, site: &str, error: &Error) -> String {
        let detail = ui::error_text(&self.strings, error);
        let mut text = self
            .strings
            .format(key, &[("site", &shown_name(site)), ("detail", &detail)]);
        if error.kind() == ErrorKind::SecretStorage && self.secret_backend == SecretBackend::Keyring
        {
            if !text.ends_with(['.', '!', '?']) {
                text.push('.');
            }
            text.push(' ');
            text.push_str(self.strings.get("secrets.keyring_hint"));
        }
        text
    }

    fn forget_saved_flags(&mut self, names: &[String]) -> Vec<String> {
        let changed = self.clear_saved_flags(names);
        if !changed.is_empty() {
            self.save_sites();
        }
        changed
    }

    pub(crate) fn clear_saved_flags(&mut self, names: &[String]) -> Vec<String> {
        let mut changed = Vec::new();
        for name in names {
            let Some((id, slot)) = SecretSlot::parse(name) else {
                continue;
            };
            let Some(mut site) = self.sites.get(id).cloned() else {
                continue;
            };
            let before = site.clone();
            match slot {
                SecretSlot::Site => site.save_secrets = false,
                SecretSlot::Jump(_) => {
                    if let Some(jump) = &mut site.jump {
                        jump.save_secret = false;
                    }
                }
                SecretSlot::Proxy => {
                    if let Some(proxy) = &mut site.proxy {
                        proxy.save_secret = false;
                    }
                }
            }
            if let Some(form) = self.site_form.as_mut().filter(|form| form.id == site.id) {
                form.forget_saved(slot);
            }
            if site != before {
                changed.push(site.name.clone());
                self.sites.upsert(site);
            }
        }
        changed
    }

    // Sites

    fn selected_folder(&self) -> String {
        match &self.site_selection {
            Some(SiteSelection::Folder(folder)) => folder.clone(),
            Some(SiteSelection::Site(id)) => self
                .sites
                .get(id)
                .map(|site| site.folder.clone())
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    fn forget_selection(&mut self, ids: &[String]) {
        if let Some(SiteSelection::Site(id)) = &self.site_selection
            && ids.contains(id)
        {
            self.site_selection = None;
        }
        if self
            .site_form
            .as_ref()
            .is_some_and(|form| ids.contains(&form.id))
        {
            self.site_form = None;
        }
    }

    fn save_site(&mut self, connect: bool) -> Task<Message> {
        let Some(form) = &mut self.site_form else {
            return Task::none();
        };
        let (mut site, secrets) = match form.to_site() {
            Ok(result) => result,
            Err(invalid) => {
                form.reveal_invalid(invalid);
                return Task::none();
            }
        };
        if let Some(existing) = self.sites.get(&site.id) {
            site.bookmarks = existing.bookmarks.clone();
        }
        let old_names = self
            .sites
            .get(&site.id)
            .map(Site::saved_secret_names)
            .unwrap_or_default();
        self.sites.upsert(site.clone());
        self.save_sites();
        self.site_form = Some(self.with_groups(SiteForm::edit(&site)));
        self.site_selection = Some(SiteSelection::Site(site.id.clone()));

        let new_names = site.saved_secret_names();
        let typed = [
            (secret_name(&site.id), secrets.main.clone()),
            (jump_secret_name(&site.id, 0), secrets.jump.clone()),
            (proxy_secret_name(&site.id), secrets.proxy.clone()),
        ];
        let mut tasks = Vec::new();
        for name in old_names.iter().filter(|name| !new_names.contains(name)) {
            tasks.push(self.store_secret(name.clone(), None));
        }
        for (name, value) in &typed {
            if let Some(value) = value
                && new_names.contains(name)
            {
                tasks.push(self.store_secret(name.clone(), Some(value.to_string())));
            }
        }
        if connect && !self.connect_form.connecting {
            self.connect_form.fill_from_site(&site);
            if let Some(value) = secrets.main {
                self.connect_form.set_secret(value.into_inner());
            }
            if let Some(value) = secrets.jump {
                self.connect_form.jump.set_secret(value.into_inner());
            }
            if let Some(value) = secrets.proxy {
                self.connect_form.proxy.set_secret(value.into_inner());
            }
            let missing: Vec<String> = new_names
                .into_iter()
                .filter(|name| {
                    typed
                        .iter()
                        .any(|(typed_name, value)| typed_name == name && value.is_none())
                })
                .collect();
            if missing.is_empty() {
                tasks.push(self.connect_when_ready());
            } else {
                tasks.push(self.load_secrets(&site.id, missing));
            }
        }
        Task::batch(tasks)
    }

    pub(crate) fn connect_site(&mut self, id: &str) -> Task<Message> {
        if self.connect_form.connecting {
            return Task::none();
        }
        let Some(site) = self.sites.get(id).cloned() else {
            return Task::none();
        };
        self.connect_form.fill_from_site(&site);
        let names = site.saved_secret_names();
        if names.is_empty() {
            self.connect_when_ready()
        } else {
            self.load_secrets(&site.id, names)
        }
    }

    pub(crate) fn open_connection(&mut self, file_system: Arc<dyn FileSystem>) -> Task<Message> {
        self.remember_connection();
        let direct = self.direct_connection();
        let site = self
            .connect_form
            .site
            .as_ref()
            .and_then(|id| self.sites.get(id))
            .cloned();
        let form = &self.connect_form;
        let main = SecretUse {
            save: form.save_password && form.uses_secret(),
            secret: form.secret().to_string(),
            from_store: form.secret_from_store,
        };
        let jump = form.uses_jump().then(|| SecretUse {
            save: form.jump.save_password && form.jump.uses_secret(),
            secret: form.jump.secret().to_string(),
            from_store: form.jump.secret_from_store,
        });
        let proxy = (form.proxy.kind.is_some() && form.proxy.uses_secret()).then(|| SecretUse {
            save: form.proxy.save_password,
            secret: form.proxy.password.to_string(),
            from_store: form.proxy.secret_from_store,
        });
        self.connect_form.clear_secrets();
        self.page = Page::Browser;
        let pane = self.focused_pane.min(self.panes.len().saturating_sub(1));
        let mut tasks = Vec::new();
        let (title, start) = match site {
            Some(mut site) => {
                let before = site.clone();
                let mut saved = site.save_secrets;
                tasks.extend(self.sync_secret(secret_name(&site.id), &mut saved, &main));
                site.save_secrets = saved;
                if let (Some(usage), Some(settings)) = (&jump, &mut site.jump) {
                    let mut saved = settings.save_secret;
                    tasks.extend(self.sync_secret(
                        jump_secret_name(&site.id, 0),
                        &mut saved,
                        usage,
                    ));
                    settings.save_secret = saved;
                }
                if let (Some(usage), Some(settings)) = (&proxy, &mut site.proxy) {
                    let mut saved = settings.save_secret;
                    tasks.extend(self.sync_secret(proxy_secret_name(&site.id), &mut saved, usage));
                    settings.save_secret = saved;
                }
                if site != before {
                    self.sites.upsert(site.clone());
                    self.save_sites();
                }
                if !site.local_path.is_empty() {
                    tasks.push(self.show_local_path(pane, site.local_path.clone()));
                }
                (
                    Some(site.name.clone()),
                    Some(site.remote_path.clone()).filter(|path| !path.is_empty()),
                )
            }
            None => (None, None),
        };
        let location = match (&self.connect_form.site, &direct) {
            (Some(id), _) => Some(Location::Site(id.clone())),
            (None, Some(connection)) => Some(Location::Direct(Box::new(connection.clone()))),
            (None, None) => None,
        };
        if let Some(location) = &location {
            self.bind_connection(location, &file_system);
        }
        if let Some(task) = self.take_reconnect(&file_system) {
            tasks.push(task);
            return Task::batch(tasks);
        }
        let origin = match &self.connect_form.site {
            Some(id) => TabOrigin::Site(id.clone()),
            None => TabOrigin::Direct,
        };
        tasks.push(self.open_tab(pane, file_system, title, start));
        self.set_origin(self.last_tab_id(), origin);
        if let Some(connection) = direct.filter(|_| self.connect_form.site.is_none()) {
            self.store
                .connections
                .insert(self.last_tab_id(), connection);
        }
        Task::batch(tasks)
    }

    fn sync_secret(
        &mut self,
        name: String,
        saved: &mut bool,
        usage: &SecretUse,
    ) -> Option<Task<Message>> {
        if usage.save && !usage.secret.is_empty() && !usage.from_store {
            *saved = true;
            Some(self.store_secret(name, Some(usage.secret.clone())))
        } else if !usage.save && *saved {
            *saved = false;
            Some(self.store_secret(name, None))
        } else {
            None
        }
    }

    fn show_local_path(&mut self, remote_pane: usize, path: String) -> Task<Message> {
        if self.panes.len() < 2 {
            let Some(pane) = self.panes.get(remote_pane) else {
                return Task::none();
            };
            if pane
                .tabs
                .iter()
                .any(|tab| tab.is_local() && tab.shows_folder(&path))
            {
                return Task::none();
            }
            return self.open_local_tab(remote_pane, Some(path));
        }
        let other = usize::from(remote_pane == 0);
        let local = self.panes[other]
            .active_tab()
            .filter(|tab| tab.is_local())
            .map(|tab| tab.id);
        let task = match local {
            Some(id) => self.navigate(id, path),
            None => self.open_local_tab(other, Some(path)),
        };
        self.focused_pane = remote_pane;
        task
    }

    pub(crate) fn current_local_folder(&self) -> Option<String> {
        self.current_folder(Tab::is_local)
    }

    pub(crate) fn current_site_folder(&self, id: &str) -> Option<String> {
        self.current_folder(|tab| tab.origin == TabOrigin::Site(id.to_string()))
    }

    fn current_folder(&self, wanted: impl Fn(&Tab) -> bool) -> Option<String> {
        let panes: Vec<&Pane> = self
            .panes
            .get(self.focused_pane)
            .into_iter()
            .chain(
                self.panes
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != self.focused_pane)
                    .map(|(_, pane)| pane),
            )
            .collect();
        let usable = |tab: &&Tab| wanted(tab) && !tab.path.is_empty();
        panes
            .iter()
            .filter_map(|pane| pane.active_tab())
            .find(usable)
            .or_else(|| panes.iter().flat_map(|pane| &pane.tabs).find(usable))
            .map(|tab| tab.path.clone())
    }

    fn with_groups(&self, form: SiteForm) -> SiteForm {
        form.with_groups(self.sites.all_folders())
    }

    fn edit_site_form(&self, id: &str) -> Option<SiteForm> {
        self.sites
            .get(id)
            .map(|site| self.with_groups(SiteForm::edit(site)))
    }

    pub(crate) fn save_sites(&mut self) -> bool {
        let Some(directory) = self.config_dir.clone() else {
            return false;
        };
        if self.refuse_unreadable(SITES_FILE) {
            return false;
        }
        let saved = self
            .adopt_stored_sites(&directory)
            .and_then(|()| self.sites.save(&directory));
        match saved {
            Ok(()) => {
                self.known_sites = self.sites.known();
                true
            }
            Err(error) => {
                self.notice = Some(
                    self.strings
                        .format("sites.save_failed", &[("detail", &error.to_string())]),
                );
                false
            }
        }
    }

    fn adopt_stored_sites(&mut self, directory: &Path) -> io::Result<()> {
        let stored = SiteList::load(directory)?;
        self.sites.adopt_added(stored, &mut self.known_sites);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use crate::connect_form::Field;
    use crate::settings::Settings;
    use crate::ui_tests::test_password;
    use hoplix_core::{Protocol, SiteList, Vault};
    use std::path::PathBuf;

    fn temporary_directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("hoplix-sites-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating the test directory failed");
        directory
    }

    fn app(directory: &std::path::Path) -> Hoplix {
        let mut app = Hoplix::with_settings(Settings::default(), Some(directory.to_path_buf()));
        app.panes.push(crate::app::Pane::default());
        app
    }

    fn site(name: &str, folder: &str) -> Site {
        Site {
            host: "files.example.test".to_string(),
            username: "demo".to_string(),
            folder: folder.to_string(),
            ..Site::new(name)
        }
    }

    // Site list

    #[test]
    fn sites_are_created_saved_and_deleted() {
        let directory = temporary_directory("crud");
        let mut app = app(&directory);
        app.sites.add_folder("Work");
        app.site_selection = Some(SiteSelection::Folder("Work".to_string()));

        let _ = app.update(Message::SiteNew);
        let form = app.site_form.as_ref().expect("form opened");
        assert!(form.is_new);
        assert_eq!(form.folder, "Work");
        let _ = app.update(Message::SiteSave { connect: false });
        assert!(app.site_form.as_ref().expect("form kept").invalid.is_some());

        let _ = app.update(Message::SiteField(crate::site_form::SiteField::Connection(
            crate::connect_form::Field::Host("files.example.test".to_string()),
        )));
        let _ = app.update(Message::SiteField(crate::site_form::SiteField::Connection(
            crate::connect_form::Field::Username("demo".to_string()),
        )));
        let _ = app.update(Message::SiteSave { connect: false });
        assert_eq!(app.sites.sites.len(), 1);
        let id = app.sites.sites[0].id.clone();
        assert_eq!(app.site_selection, Some(SiteSelection::Site(id.clone())));
        let stored = SiteList::load(&directory).expect("sites saved");
        assert_eq!(stored.sites[0].folder, "Work");

        let _ = app.update(Message::SiteDuplicate);
        assert_eq!(app.sites.sites.len(), 2);

        let _ = app.update(Message::SiteSelected(SiteSelection::Folder(
            "Work".to_string(),
        )));
        let _ = app.update(Message::SiteDelete);
        assert_eq!(
            app.dialog,
            Some(Dialog::DeleteSiteFolder {
                folder: "Work".to_string(),
                sites: 2
            })
        );
        let _ = app.update(Message::DialogConfirmed);
        assert!(app.sites.sites.is_empty());
        assert!(app.site_form.is_none());
        assert!(SiteList::load(&directory).expect("saved").sites.is_empty());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn folders_are_created_below_the_selection() {
        let directory = temporary_directory("folders");
        let mut app = app(&directory);
        app.sites.upsert(site("Web", "Work"));
        let id = app.sites.sites[0].id.clone();
        let _ = app.update(Message::SiteSelected(SiteSelection::Site(id)));
        let _ = app.update(Message::SiteFolderNew);
        assert!(!app.dialog.as_ref().is_some_and(Dialog::can_confirm));
        let _ = app.update(Message::DialogInput("Clients".to_string()));
        let _ = app.update(Message::DialogConfirmed);
        assert_eq!(
            app.site_selection,
            Some(SiteSelection::Folder("Work/Clients".to_string()))
        );
        assert!(
            app.sites
                .all_folders()
                .contains(&"Work/Clients".to_string())
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn unreadable_site_lists_are_not_overwritten_and_keep_their_secrets() {
        let directory = temporary_directory("unreadable");
        let master = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        vault
            .set(&secret_name("abc"), &test_password())
            .expect("stored");
        let stored = b"[site]\nid = abc\nname = Caf\xe9\nsave_secrets = true\n".to_vec();
        std::fs::write(directory.join(SITES_FILE), &stored).expect("writing failed");
        let mut app = app(&directory);
        let loaded = SiteList::load(&directory);
        app.sites = app.loaded(SITES_FILE, loaded);
        assert!(app.sites.sites.is_empty());
        assert!(app.notice.is_some());

        app.sites.upsert(site("Web", ""));
        app.save_sites();
        assert_eq!(
            std::fs::read(directory.join(SITES_FILE)).expect("readable"),
            stored
        );
        let _ = app.update(Message::VaultUnlocked(Ok(vault)));
        assert_eq!(
            app.vault.as_ref().expect("unlocked").names(),
            [secret_name("abc")]
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn sites_added_by_other_programs_are_kept() {
        let directory = temporary_directory("added");
        let master = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut app = app(&directory);
        let web = site("Web", "");
        app.sites.upsert(web.clone());
        app.save_sites();

        let mut imported = site("Imported", "");
        imported.save_secrets = true;
        let mut list = SiteList::load(&directory).expect("readable");
        list.upsert(imported.clone());
        list.save(&directory).expect("saved");
        vault
            .set(&secret_name(&imported.id), &test_password())
            .expect("stored");

        let _ = app.update(Message::VaultUnlocked(Ok(vault)));
        assert_eq!(
            app.vault.as_ref().expect("unlocked").names(),
            [secret_name(&imported.id)]
        );
        assert!(app.sites.get(&imported.id).is_some());
        app.sites.remove(&web.id);
        app.save_sites();
        let stored = SiteList::load(&directory).expect("readable");
        assert_eq!(stored.sites, [imported]);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn passwords_saved_by_other_programs_are_kept_and_a_new_master_password_is_asked_for() {
        let directory = temporary_directory("vault-elsewhere");
        let master = test_password();
        Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut app = app(&directory);
        let [own, other, later] = ["Own", "Other", "Later"].map(|name| {
            let mut saved = site(name, "");
            saved.save_secrets = true;
            app.sites.upsert(saved.clone());
            secret_name(&saved.id)
        });
        app.save_sites();
        let unlocked = Vault::unlock(&directory, &master).expect("unlocked");
        let _ = app.update(Message::VaultUnlocked(Ok(unlocked)));

        let mut elsewhere = Vault::unlock(&directory, &master).expect("unlocked");
        elsewhere
            .set(&other, &test_password())
            .expect("stored elsewhere");
        let _ = app.store_secret(own.clone(), Some(test_password()));
        let stored = Vault::unlock(&directory, &master).expect("unlocked");
        assert_eq!(stored.names(), sorted(&[&own, &other]));

        let renewed = test_password();
        elsewhere
            .change_password(&renewed)
            .expect("changed elsewhere");
        let secret = test_password();
        let _ = app.store_secret(later.clone(), Some(secret.clone()));
        assert!(app.vault.is_none());
        assert!(matches!(
            app.dialog,
            Some(Dialog::MasterPassword {
                mode: MasterMode::Unlock,
                ..
            })
        ));
        let unlocked = Vault::unlock(&directory, &renewed).expect("renewed");
        assert_eq!(unlocked.names(), sorted(&[&own, &other]));
        let _ = app.update(Message::VaultUnlocked(Ok(unlocked)));
        let stored = Vault::unlock(&directory, &renewed).expect("renewed");
        assert_eq!(stored.names(), sorted(&[&own, &other, &later]));
        assert!(
            stored.get(&later).expect("readable").as_deref() == Some(secret.as_str()),
            "the secret saved meanwhile is lost"
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    fn sorted(names: &[&String]) -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|name| (*name).clone()).collect();
        names.sort();
        names
    }

    // Connecting

    #[test]
    fn sites_without_saved_passwords_open_the_connect_page() {
        let directory = temporary_directory("connect");
        let mut app = app(&directory);
        app.sites.upsert(site("Web", ""));
        let id = app.sites.sites[0].id.clone();
        let _ = app.update(Message::SiteConnect(id.clone()));
        assert_eq!(app.page, Page::Connect);
        assert_eq!(app.connect_form.site.as_deref(), Some(id.as_str()));
        assert_eq!(app.connect_form.host, "files.example.test");
        assert!(!app.connect_form.connecting);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_running_connection_keeps_its_form() {
        let directory = temporary_directory("busy");
        let mut app = app(&directory);
        app.sites.upsert(site("Web", ""));
        let id = app.sites.sites[0].id.clone();
        app.connect_form.host = "first.example.test".to_string();
        app.connect_form.connecting = true;
        let _ = app.update(Message::SiteConnect(id));
        let _ = app.update(Message::ConnectField(Field::Protocol(Protocol::Ftp)));
        let _ = app.update(Message::ConnectSubmitted);
        assert_eq!(app.connect_form.site, None);
        assert_eq!(app.connect_form.host, "first.example.test");
        assert_eq!(app.connect_form.protocol, Protocol::default());
        let _ = app.update(Message::ConnectField(Field::ToggleAdvanced));
        assert!(app.connect_form.advanced_open);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn a_running_connection_ignores_recent_and_saved_connections() {
        let directory = temporary_directory("busy-recent");
        let mut app = app(&directory);
        app.recent.record(hoplix_core::RecentConnection {
            host: "recent.example.test".to_string(),
            username: "demo".to_string(),
            port: Protocol::default().default_port(),
            ..hoplix_core::RecentConnection::default()
        });
        let saved = site("Web", "");
        app.sites.upsert(saved.clone());
        app.site_form = Some(SiteForm::edit(&saved));
        app.connect_form.host = "first.example.test".to_string();
        app.connect_form.connecting = true;
        assert!(app.palette_items().iter().all(|item| !matches!(
            item.action,
            Action::ConnectRecent(_) | Action::ConnectSite(_)
        )));

        let _ = app.update(Message::RunAction(Action::ConnectRecent(0)));
        let _ = app.update(Message::RecentSelected(0));
        let _ = app.update(Message::SiteSave { connect: true });
        assert!(app.connect_form.connecting);
        assert_eq!(app.connect_form.host, "first.example.test");
        assert_eq!(app.connect_form.site, None);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn locked_vaults_ask_for_the_master_password_first() {
        let directory = temporary_directory("locked");
        let master = test_password();
        Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut app = app(&directory);
        assert_eq!(app.secret_backend, SecretBackend::Vault);
        let mut saved = site("Web", "");
        saved.save_secrets = true;
        app.sites.upsert(saved.clone());

        let _ = app.update(Message::SiteConnect(saved.id.clone()));
        assert!(matches!(
            app.dialog,
            Some(Dialog::MasterPassword {
                mode: MasterMode::Unlock,
                ..
            })
        ));
        assert_eq!(
            app.pending,
            Some(PendingAction::Connect {
                site: saved.id.clone(),
                names: vec![secret_name(&saved.id)],
                store: Vec::new(),
            })
        );

        let error = Error::new(ErrorKind::WrongMasterPassword, "");
        let _ = app.update(Message::VaultUnlocked(Err(error.clone())));
        assert!(matches!(
            &app.dialog,
            Some(Dialog::MasterPassword { error: Some(shown), busy: false, .. }) if *shown == error
        ));

        let secret = test_password();
        let mut vault = Vault::unlock(&directory, &master).expect("unlocked");
        vault.set(&secret_name(&saved.id), &secret).expect("stored");
        vault.set("site/orphan", &test_password()).expect("stored");
        let _ = app.update(Message::VaultUnlocked(Ok(vault)));
        assert_eq!(app.dialog, None);
        assert_eq!(app.pending, None);
        assert!(app.connect_form.connecting);
        assert!(
            *app.connect_form.password == secret,
            "the stored password was not filled in"
        );
        assert_eq!(
            app.vault.as_ref().expect("unlocked").names(),
            [secret_name(&saved.id)]
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn typed_secrets_are_stored_when_saving_and_connecting_unlocks_the_vault() {
        use crate::route_form::{JumpField, ProxyField};
        use crate::site_form::SiteField;
        use hoplix_core::ProxyKind;

        let directory = temporary_directory("save-connect-locked");
        let master = test_password();
        let mut vault = Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut saved = site("Web", "");
        saved.save_secrets = true;
        let main = test_password();
        vault.set(&secret_name(&saved.id), &main).expect("stored");
        let mut app = app(&directory);
        app.sites.upsert(saved.clone());
        let _ = app.update(Message::SiteSelected(SiteSelection::Site(saved.id.clone())));

        let jump = test_password();
        let proxy = test_password();
        let fields = [
            Field::Jump(JumpField::Enabled(true)),
            Field::Jump(JumpField::Host("bastion.test".to_string())),
            Field::Jump(JumpField::Username("hop".to_string())),
            Field::Jump(JumpField::Password(jump.clone().into())),
            Field::Jump(JumpField::SavePassword(true)),
            Field::Proxy(ProxyField::Kind(Some(ProxyKind::Http))),
            Field::Proxy(ProxyField::Host("proxy.test".to_string())),
            Field::Proxy(ProxyField::Username("me".to_string())),
            Field::Proxy(ProxyField::Password(proxy.clone().into())),
            Field::Proxy(ProxyField::SavePassword(true)),
        ];
        for field in fields {
            let _ = app.update(Message::SiteField(SiteField::Connection(field)));
        }
        let _ = app.update(Message::SiteSave { connect: true });
        assert!(matches!(
            app.dialog,
            Some(Dialog::MasterPassword {
                mode: MasterMode::Unlock,
                ..
            })
        ));
        assert_eq!(
            app.pending,
            Some(PendingAction::Connect {
                site: saved.id.clone(),
                names: vec![secret_name(&saved.id)],
                store: vec![
                    (jump_secret_name(&saved.id, 0), jump.clone().into()),
                    (proxy_secret_name(&saved.id), proxy.clone().into()),
                ],
            })
        );

        let vault = Vault::unlock(&directory, &master).expect("unlocked");
        let _ = app.update(Message::VaultUnlocked(Ok(vault)));
        assert_eq!(app.pending, None);
        assert!(app.connect_form.connecting);
        assert!(
            *app.connect_form.password == main,
            "the password was not filled in"
        );
        assert!(app.connect_form.secret_from_store);
        assert!(!app.connect_form.jump.secret_from_store);
        let stored = Vault::unlock(&directory, &master).expect("unlocked");
        for (name, secret) in [
            (secret_name(&saved.id), main),
            (jump_secret_name(&saved.id, 0), jump),
            (proxy_secret_name(&saved.id), proxy),
        ] {
            assert!(
                stored.get(&name).expect("readable") == Some(secret),
                "the vault did not get every saved password"
            );
        }
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn unlocked_vaults_store_and_forget_site_secrets() {
        let directory = temporary_directory("store");
        let master = test_password();
        let vault = Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut app = app(&directory);
        app.vault = Some(vault);
        let mut saved = site("Web", "");
        saved.save_secrets = true;
        app.sites.upsert(saved.clone());

        let secret = test_password();
        let _ = app.store_secret(secret_name(&saved.id), Some(secret.clone()));
        assert!(
            Vault::unlock(&directory, &master)
                .expect("unlocked")
                .get(&secret_name(&saved.id))
                .expect("readable")
                .as_deref()
                == Some(secret.as_str()),
            "the vault did not get the secret"
        );
        let _ = app.update(Message::SiteSelected(SiteSelection::Site(saved.id.clone())));
        let _ = app.update(Message::SiteDelete);
        let _ = app.update(Message::DialogConfirmed);
        assert!(
            Vault::unlock(&directory, &master)
                .expect("unlocked")
                .names()
                .is_empty()
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn secrets_for_a_locked_vault_wait_together() {
        let directory = temporary_directory("queue");
        let master = test_password();
        Vault::create_with_iterations(&directory, &master, 1_000).expect("created");
        let mut app = app(&directory);
        let mut first = site("Web", "");
        first.save_secrets = true;
        let mut second = site("Shop", "");
        second.save_secrets = true;
        app.sites.upsert(first.clone());
        app.sites.upsert(second.clone());

        let secrets = [test_password(), test_password()];
        let _ = app.store_secret(secret_name(&first.id), Some(secrets[0].clone()));
        let _ = app.store_secret(secret_name(&second.id), Some(secrets[1].clone()));
        assert_eq!(
            app.pending,
            Some(PendingAction::StoreSecrets(vec![
                (secret_name(&first.id), secrets[0].clone().into()),
                (secret_name(&second.id), secrets[1].clone().into()),
            ]))
        );
        let vault = Vault::unlock(&directory, &master).expect("unlocked");
        let _ = app.update(Message::VaultUnlocked(Ok(vault)));
        assert_eq!(app.pending, None);
        let stored = Vault::unlock(&directory, &master).expect("unlocked");
        for (site, secret) in [&first, &second].into_iter().zip(&secrets) {
            assert!(
                stored
                    .get(&secret_name(&site.id))
                    .expect("readable")
                    .as_ref()
                    == Some(secret),
                "the vault did not get the secret of {}",
                site.name
            );
        }
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn master_dialogs_validate_their_input() {
        let directory = temporary_directory("master");
        let mut app = app(&directory);
        let _ = app.update(Message::SecretBackendSelected(SecretBackend::Vault));
        let can = |app: &Hoplix| app.dialog.as_ref().is_some_and(Dialog::can_confirm);
        assert!(!can(&app));
        let chosen = test_password();
        let _ = app.update(Message::MasterPasswordInput(chosen.clone().into()));
        assert!(!can(&app));
        let _ = app.update(Message::MasterConfirmInput(test_password().into()));
        assert!(!can(&app));
        let _ = app.update(Message::MasterConfirmInput(chosen.clone().into()));
        assert!(can(&app));
        let dialog = format!("{:?}", app.dialog);
        let pending = format!(
            "{:?}",
            PendingAction::StoreSecrets(vec![("site/a".to_string(), chosen.clone().into())])
        );
        let message = format!("{:?}", Message::MasterConfirmInput(chosen.clone().into()));
        let loaded = format!(
            "{:?}",
            Message::SecretsLoaded(
                "site".to_string(),
                Ok(vec![("site/a".to_string(), Some(chosen.clone().into()))]),
            )
        );
        for output in [dialog, pending, message, loaded] {
            assert!(
                output.contains("***"),
                "Debug output lacks the redaction marker"
            );
            assert!(
                !output.contains(&chosen),
                "Debug output reveals the password"
            );
        }
        let _ = app.update(Message::DialogCancelled);
        assert_eq!(app.dialog, None);
        assert_eq!(app.secret_backend, SecretBackend::Keyring);
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn connect_forms_can_become_sites() {
        let directory = temporary_directory("save-as");
        let mut app = app(&directory);
        app.connect_form.apply(crate::connect_form::Field::Host(
            "ftp.example.test".to_string(),
        ));
        let _ = app.update(Message::ConnectSaveAsSite);
        assert_eq!(app.page, Page::Sites);
        let form = app.site_form.as_ref().expect("form opened");
        assert!(form.is_new);
        assert_eq!(form.name, "ftp.example.test");
        assert!(app.sites.sites.is_empty());
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
