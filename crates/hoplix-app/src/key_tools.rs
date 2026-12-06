use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hoplix_core::{
    Authentication, ConnectionOptions, Error, ErrorKind, GeneratedKey, HostKeyTrust, KeyInstall,
    SSH_FOLDER, SecretBackend, SiteAuth, TrustStore, existing_key_files, generate_key,
    install_public_key, is_safe_local_name, key_file_name, private_key_path, public_key_path,
    read_public_key, secret_name,
};
use iced::Task;

use crate::app::{Dialog, Hoplix, Message, host_key_dialog, pending_trust};
use crate::connect_form::{AuthMethod, ConnectForm, Field};
use crate::folder_chooser::ChooserTarget;
use crate::format::clean_path;
use crate::secret_text::SecretText;
use crate::site_form::SiteField;
use crate::ui;

// Constants

pub const KEY_FOLDER_INPUT: &str = "key-folder";
pub const KEY_NAME_INPUT: &str = "key-name";
pub const KEY_COMMENT_INPUT: &str = "key-comment";
pub const KEY_PASSPHRASE_INPUT: &str = "key-passphrase";
pub const KEY_CONFIRM_INPUT: &str = "key-confirm";
pub const KEY_PUBLIC_INPUT: &str = "key-public";
pub const KEY_PASSWORD_INPUT: &str = "key-password";

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTarget {
    Connect,
    Site,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadSignIn {
    Password,
    Agent,
    KeyFile(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct KeyGenDialog {
    pub target: KeyTarget,
    pub folder: String,
    pub name: String,
    pub comment: String,
    pub passphrase: String,
    pub confirm: String,
    pub overwrite: bool,
    pub can_copy: bool,
    pub busy: bool,
    pub error: Option<Error>,
    pub generated: Option<GeneratedKey>,
    existing: Vec<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CopyIdDialog {
    pub target: KeyTarget,
    pub address: String,
    pub public_path: String,
    pub fingerprint: Option<String>,
    pub sign_in: UploadSignIn,
    pub password: String,
    pub busy: bool,
    pub error: Option<Error>,
    pub installed: Option<KeyInstall>,
    pub uses_key: bool,
    pub trusted: Vec<HostKeyTrust>,
}

#[derive(Debug, Clone)]
pub enum KeyMessage {
    OpenGenerate(KeyTarget),
    OpenCopy(KeyTarget),
    HomeResolved(Result<String, Error>),
    Folder(String),
    Name(String),
    Comment(String),
    Passphrase(SecretText),
    Confirm(SecretText),
    Overwrite(bool),
    ChooseFolder,
    Generated(Result<GeneratedKey, Error>),
    PublicPath(String),
    Password(SecretText),
    PasswordLoaded(Result<Option<SecretText>, Error>),
    Copied(Result<KeyInstall, Error>),
}

// Dialogs

impl KeyGenDialog {
    pub fn private_path(&self) -> PathBuf {
        Path::new(clean_path(&self.folder)).join(clean_path(&self.name))
    }

    pub fn existing_files(&self) -> &[PathBuf] {
        &self.existing
    }

    // The view asks on every redraw, so the files are only looked up when the location changes.
    fn find_existing_files(&mut self) {
        self.existing = if self.has_location() {
            existing_key_files(&self.private_path())
        } else {
            Vec::new()
        };
    }

    pub fn passphrases_differ(&self) -> bool {
        !self.confirm.is_empty() && self.passphrase != self.confirm
    }

    fn has_location(&self) -> bool {
        !clean_path(&self.folder).is_empty() && is_safe_local_name(clean_path(&self.name))
    }

    pub fn can_confirm(&self) -> bool {
        if self.generated.is_some() {
            return self.can_copy;
        }
        !self.busy
            && self.has_location()
            && !self.comment.contains(['\n', '\r'])
            && self.passphrase == self.confirm
            && (self.overwrite || self.existing_files().is_empty())
    }
}

impl CopyIdDialog {
    pub fn needs_password(&self) -> bool {
        self.sign_in == UploadSignIn::Password
    }

    pub fn can_confirm(&self) -> bool {
        if self.installed.is_some() {
            return !self.uses_key;
        }
        !self.busy
            && self.fingerprint.is_some()
            && (!self.needs_password() || !self.password.is_empty())
    }

    fn private_path(&self) -> Option<PathBuf> {
        private_key_path(Path::new(clean_path(&self.public_path)))
    }
}

impl fmt::Debug for KeyGenDialog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("KeyGenDialog")
            .field("target", &self.target)
            .field("folder", &self.folder)
            .field("name", &self.name)
            .field("comment", &self.comment)
            .field("overwrite", &self.overwrite)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .field("generated", &self.generated)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CopyIdDialog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CopyIdDialog")
            .field("target", &self.target)
            .field("address", &self.address)
            .field("public_path", &self.public_path)
            .field("fingerprint", &self.fingerprint)
            .field("sign_in", &self.sign_in)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .field("installed", &self.installed)
            .finish_non_exhaustive()
    }
}

fn upload_sign_in(form: &ConnectForm, public_path: &str) -> UploadSignIn {
    match form.effective_method() {
        AuthMethod::Agent => UploadSignIn::Agent,
        AuthMethod::KeyFile => {
            let current = clean_path(&form.key_path);
            let copied = private_key_path(Path::new(clean_path(public_path)));
            if !current.is_empty()
                && copied.as_deref() != Some(Path::new(current))
                && Path::new(current).is_file()
            {
                UploadSignIn::KeyFile(current.to_string())
            } else {
                UploadSignIn::Password
            }
        }
        AuthMethod::Password | AuthMethod::Anonymous => UploadSignIn::Password,
    }
}

fn fingerprint_of(public_path: &str) -> Option<String> {
    let path = clean_path(public_path);
    if path.is_empty() {
        return None;
    }
    read_public_key(Path::new(path))
        .ok()
        .map(|key| key.fingerprint)
}

fn address(form: &ConnectForm) -> String {
    let host = form.host.trim();
    let port = form.port.trim();
    let user = form.username.trim();
    let host = if port.is_empty() {
        host.to_string()
    } else {
        format!("{host}:{port}")
    };
    if user.is_empty() {
        host
    } else {
        format!("{user}@{host}")
    }
}

// Messages

impl Hoplix {
    pub(crate) fn update_keys(&mut self, message: KeyMessage) -> Task<Message> {
        match message {
            KeyMessage::OpenGenerate(target) => return self.open_key_generator(target),
            KeyMessage::OpenCopy(target) => return self.open_copy_id(target, None),
            KeyMessage::HomeResolved(result) => self.finish_home(result),
            KeyMessage::ChooseFolder => return self.choose_key_folder(),
            KeyMessage::Generated(result) => self.finish_generate(result),
            KeyMessage::PasswordLoaded(result) => {
                if let (Some(Dialog::CopyId(dialog)), Ok(Some(password))) =
                    (&mut self.dialog, result)
                    && dialog.password.is_empty()
                {
                    dialog.password = password.into_inner();
                }
            }
            KeyMessage::Copied(result) => self.finish_copy(result),
            field => self.edit_key_dialog(field),
        }
        Task::none()
    }

    fn key_form(&self, target: KeyTarget) -> Option<&ConnectForm> {
        match target {
            KeyTarget::Connect => Some(&self.connect_form),
            KeyTarget::Site => self.site_form.as_ref().map(|form| &form.connection),
        }
    }

    fn edit_key_form(&mut self, target: KeyTarget, field: Field) {
        match target {
            KeyTarget::Connect => self.connect_form.edit(field),
            KeyTarget::Site => {
                if let Some(form) = &mut self.site_form {
                    form.apply(SiteField::Connection(field));
                }
            }
        }
    }

    fn key_site_id(&self, target: KeyTarget) -> Option<String> {
        match target {
            KeyTarget::Connect => self.connect_form.site.clone(),
            KeyTarget::Site => self
                .site_form
                .as_ref()
                .filter(|form| !form.is_new)
                .map(|form| form.id.clone()),
        }
    }

    fn key_label(&self, target: KeyTarget) -> String {
        let site_name = match target {
            KeyTarget::Site => self.site_form.as_ref().map(|form| form.name.clone()),
            KeyTarget::Connect => self
                .connect_form
                .site
                .as_ref()
                .and_then(|id| self.sites.get(id))
                .map(|site| site.name.clone()),
        };
        site_name
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                self.key_form(target)
                    .map(|form| form.host.trim().to_string())
            })
            .unwrap_or_default()
    }

    fn resolve_key_home(&self) -> Task<Message> {
        let local = Arc::clone(&self.services.local);
        Task::perform(async move { local.home().await }, |result| {
            Message::Key(KeyMessage::HomeResolved(result))
        })
    }

    // Generation

    fn open_key_generator(&mut self, target: KeyTarget) -> Task<Message> {
        let Some(form) = self.key_form(target) else {
            return Task::none();
        };
        let user = form.username.trim();
        let host = form.host.trim();
        let comment = match (user.is_empty(), host.is_empty()) {
            (false, false) => format!("{user}@{host}"),
            (true, false) => host.to_string(),
            _ => user.to_string(),
        };
        let can_copy = form.protocol.uses_ssh();
        self.dialog = Some(Dialog::KeyGen(Box::new(KeyGenDialog {
            target,
            folder: String::new(),
            name: key_file_name(&self.key_label(target)),
            comment,
            passphrase: String::new(),
            confirm: String::new(),
            overwrite: false,
            can_copy,
            busy: false,
            error: None,
            generated: None,
            existing: Vec::new(),
        })));
        Task::batch([self.resolve_key_home(), ui::focus_id(KEY_NAME_INPUT)])
    }

    fn finish_home(&mut self, result: Result<String, Error>) {
        let Ok(home) = result else {
            return;
        };
        let folder = self.services.local.join(&home, SSH_FOLDER);
        let label = match &self.dialog {
            Some(Dialog::CopyId(dialog)) => self.key_label(dialog.target),
            _ => String::new(),
        };
        match &mut self.dialog {
            Some(Dialog::KeyGen(dialog)) if dialog.folder.is_empty() => {
                dialog.folder = folder;
                dialog.find_existing_files();
            }
            Some(Dialog::CopyId(dialog)) if dialog.public_path.is_empty() => {
                let name = key_file_name(&label);
                let public = public_key_path(&Path::new(&folder).join(name));
                dialog.public_path = public.to_string_lossy().into_owned();
                dialog.fingerprint = fingerprint_of(&dialog.public_path);
            }
            _ => {}
        }
    }

    fn edit_key_dialog(&mut self, field: KeyMessage) {
        match &mut self.dialog {
            Some(Dialog::KeyGen(dialog)) if dialog.generated.is_none() => {
                match field {
                    KeyMessage::Folder(folder) => {
                        dialog.folder = folder;
                        dialog.find_existing_files();
                    }
                    KeyMessage::Name(name) => {
                        dialog.name = name;
                        dialog.find_existing_files();
                    }
                    KeyMessage::Comment(comment) => dialog.comment = comment,
                    KeyMessage::Passphrase(passphrase) => {
                        dialog.passphrase = passphrase.into_inner()
                    }
                    KeyMessage::Confirm(confirm) => dialog.confirm = confirm.into_inner(),
                    KeyMessage::Overwrite(overwrite) => dialog.overwrite = overwrite,
                    _ => return,
                }
                dialog.error = None;
            }
            Some(Dialog::CopyId(dialog)) if dialog.installed.is_none() => {
                match field {
                    KeyMessage::PublicPath(path) => {
                        dialog.fingerprint = fingerprint_of(&path);
                        dialog.public_path = path;
                    }
                    KeyMessage::Password(password) => dialog.password = password.into_inner(),
                    _ => return,
                }
                dialog.error = None;
                let target = dialog.target;
                let public_path = dialog.public_path.clone();
                let sign_in = self
                    .key_form(target)
                    .map(|form| upload_sign_in(form, &public_path));
                if let (Some(Dialog::CopyId(dialog)), Some(sign_in)) = (&mut self.dialog, sign_in) {
                    dialog.sign_in = sign_in;
                }
            }
            _ => {}
        }
    }

    fn choose_key_folder(&mut self) -> Task<Message> {
        let Some(Dialog::KeyGen(dialog)) = self.dialog.take() else {
            return Task::none();
        };
        let folder = clean_path(&dialog.folder).to_string();
        let start = Some(folder).filter(|folder| Path::new(folder).is_dir());
        self.parked_dialog = Some(Dialog::KeyGen(dialog));
        self.open_folder_chooser(ChooserTarget::KeyFolder, start)
    }

    pub(crate) fn return_from_key_folder(&mut self, folder: Option<String>) {
        if let Some(Dialog::KeyGen(mut dialog)) = self.parked_dialog.take() {
            if let Some(folder) = folder {
                dialog.folder = folder;
                dialog.error = None;
                dialog.find_existing_files();
            }
            self.dialog = Some(Dialog::KeyGen(dialog));
        }
    }

    pub(crate) fn confirm_key_dialog(&mut self) -> Task<Message> {
        match &self.dialog {
            Some(Dialog::KeyGen(dialog)) => match &dialog.generated {
                Some(generated) => {
                    let target = dialog.target;
                    let public = generated.public_path.to_string_lossy().into_owned();
                    self.open_copy_id(target, Some(public))
                }
                None => self.start_generate(),
            },
            Some(Dialog::CopyId(dialog)) if dialog.installed.is_some() => {
                let target = dialog.target;
                let private = dialog.private_path();
                self.dialog = None;
                if let Some(private) = private {
                    self.edit_key_form(target, Field::Method(AuthMethod::KeyFile));
                    self.edit_key_form(
                        target,
                        Field::KeyPath(private.to_string_lossy().into_owned()),
                    );
                }
                Task::none()
            }
            Some(Dialog::CopyId(_)) => self.start_copy(),
            _ => Task::none(),
        }
    }

    fn start_generate(&mut self) -> Task<Message> {
        let Some(Dialog::KeyGen(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let path = dialog.private_path();
        let comment = dialog.comment.trim().to_string();
        // The fields keep the passphrase until the key exists, so a retry after an error
        // cannot silently create an unprotected key.
        let passphrase = Some(dialog.passphrase.clone()).filter(|text| !text.is_empty());
        let overwrite = dialog.overwrite;
        dialog.busy = true;
        dialog.error = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    generate_key(&path, &comment, passphrase.as_deref(), overwrite)
                })
                .await
                .unwrap_or_else(|error| Err(Error::new(ErrorKind::Other, error.to_string())))
            },
            |result| Message::Key(KeyMessage::Generated(result)),
        )
    }

    fn finish_generate(&mut self, result: Result<GeneratedKey, Error>) {
        let Some(Dialog::KeyGen(dialog)) = &mut self.dialog else {
            return;
        };
        dialog.busy = false;
        match result {
            Ok(generated) => {
                dialog.passphrase.clear();
                dialog.confirm.clear();
                let target = dialog.target;
                let private = generated.private_path.to_string_lossy().into_owned();
                dialog.generated = Some(generated);
                if self
                    .key_form(target)
                    .is_some_and(|form| form.effective_method() == AuthMethod::KeyFile)
                {
                    self.edit_key_form(target, Field::KeyPath(private));
                }
            }
            Err(error) => {
                dialog.find_existing_files();
                dialog.error = Some(error);
            }
        }
    }

    // Upload

    fn open_copy_id(&mut self, target: KeyTarget, public_path: Option<String>) -> Task<Message> {
        let Some(form) = self.key_form(target) else {
            return Task::none();
        };
        let public_path = public_path
            .or_else(|| {
                let current = clean_path(&form.key_path);
                (!current.is_empty()).then(|| {
                    public_key_path(Path::new(current))
                        .to_string_lossy()
                        .into_owned()
                })
            })
            .unwrap_or_default();
        let private = private_key_path(Path::new(&public_path));
        let uses_key = form.effective_method() == AuthMethod::KeyFile
            && private.as_deref() == Some(Path::new(clean_path(&form.key_path)));
        let dialog = CopyIdDialog {
            target,
            address: address(form),
            fingerprint: fingerprint_of(&public_path),
            sign_in: upload_sign_in(form, &public_path),
            password: form.password.to_string(),
            public_path,
            busy: false,
            error: None,
            installed: None,
            uses_key,
            trusted: Vec::new(),
        };
        let needs_home = dialog.public_path.is_empty();
        let needs_password = dialog.needs_password() && dialog.password.is_empty();
        self.dialog = Some(Dialog::CopyId(Box::new(dialog)));
        let mut tasks = vec![ui::focus_id(KEY_PASSWORD_INPUT)];
        if needs_home {
            tasks.push(self.resolve_key_home());
        }
        if needs_password && let Some(id) = self.key_site_id(target) {
            tasks.push(self.load_site_password(&id));
        }
        Task::batch(tasks)
    }

    fn load_site_password(&mut self, id: &str) -> Task<Message> {
        let Some(site) = self.sites.get(id) else {
            return Task::none();
        };
        if !site.save_secrets || site.effective_auth() != SiteAuth::Password {
            return Task::none();
        }
        let name = secret_name(&site.id);
        let loaded = |result: Result<Option<String>, Error>| {
            Message::Key(KeyMessage::PasswordLoaded(
                result.map(|secret| secret.map(SecretText::from)),
            ))
        };
        match (self.secret_backend, &self.vault) {
            (SecretBackend::Keyring, _) => {
                let keyring = self.services.keyring.clone();
                Task::perform(async move { keyring.get(&name).await }, loaded)
            }
            (SecretBackend::Vault, Some(vault)) => Task::done(loaded(vault.get(&name))),
            (SecretBackend::Vault, None) => Task::none(),
        }
    }

    fn start_copy(&mut self) -> Task<Message> {
        let Some(Dialog::CopyId(dialog)) = &self.dialog else {
            return Task::none();
        };
        let target = dialog.target;
        let public_path = dialog.public_path.clone();
        let sign_in = dialog.sign_in.clone();
        let password = dialog.password.clone();
        let trusted = dialog.trusted.clone();
        let key = match read_public_key(Path::new(clean_path(&public_path))) {
            Ok(key) => key,
            Err(error) => {
                self.fail_copy(error);
                return Task::none();
            }
        };
        let authentication = match sign_in {
            UploadSignIn::Password => Authentication::Password(password),
            UploadSignIn::Agent => Authentication::Agent,
            UploadSignIn::KeyFile(path) => Authentication::KeyFile {
                path: PathBuf::from(path),
                passphrase: self
                    .key_form(target)
                    .map(|form| form.passphrase.to_string())
                    .filter(|passphrase| !passphrase.is_empty()),
            },
        };
        let Some(form) = self.key_form(target) else {
            return Task::none();
        };
        let mut probe = form.clone();
        probe.method = AuthMethod::Password;
        let prepared = probe
            .to_params()
            .and_then(|params| form.to_route().map(|route| (params, route)));
        let (mut params, route) = match prepared {
            Ok(prepared) => prepared,
            Err(invalid) => {
                let text = self.strings.get(invalid.key()).to_string();
                self.fail_copy(Error::new(ErrorKind::Other, text));
                return Task::none();
            }
        };
        params.authentication = authentication;
        let site_options = self
            .key_site_id(target)
            .and_then(|id| self.sites.get(&id))
            .map(|site| site.options.clone())
            .unwrap_or_default();
        let options = ConnectionOptions {
            base_path: String::new(),
            ..site_options
        };
        let Some(trust_store) = self.config_dir.as_deref().map(TrustStore::in_directory) else {
            self.fail_copy(Error::new(ErrorKind::Other, "known_hosts"));
            return Task::none();
        };
        let connecting = (self.services.connector)(params, route, options, trust_store, trusted);
        if let Some(Dialog::CopyId(dialog)) = &mut self.dialog {
            dialog.busy = true;
            dialog.error = None;
        }
        Task::perform(
            async move {
                let file_system = connecting.await?;
                let installed = install_public_key(file_system.as_ref(), &key).await;
                file_system.close().await;
                installed
            },
            |result| Message::Key(KeyMessage::Copied(result)),
        )
    }

    fn fail_copy(&mut self, error: Error) {
        if let Some(Dialog::CopyId(dialog)) = &mut self.dialog {
            dialog.busy = false;
            dialog.error = Some(error);
        }
    }

    fn finish_copy(&mut self, result: Result<KeyInstall, Error>) {
        let Some(Dialog::CopyId(dialog)) = &mut self.dialog else {
            return;
        };
        if !dialog.busy {
            return;
        }
        dialog.busy = false;
        let error = match result {
            Ok(installed) => {
                dialog.password.clear();
                dialog.installed = Some(installed);
                return;
            }
            Err(error) => error,
        };
        let upload = dialog.clone();
        let question = self.key_form(upload.target).and_then(|form| {
            pending_trust(&error, &upload.trusted, form)
                .map(|pending| host_key_dialog(&error, pending, form, Some(upload)))
        });
        match question {
            Some(question) => self.dialog = Some(question),
            None => self.fail_copy(error),
        }
    }

    pub(crate) fn resume_copy(
        &mut self,
        mut upload: Box<CopyIdDialog>,
        trust: Option<HostKeyTrust>,
    ) -> Task<Message> {
        let Some(trust) = trust else {
            upload.trusted.clear();
            self.dialog = Some(Dialog::CopyId(upload));
            return ui::focus_id(KEY_PASSWORD_INPUT);
        };
        upload.trusted.push(trust);
        self.dialog = Some(Dialog::CopyId(upload));
        self.start_copy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_tests::test_password;

    #[test]
    fn debug_output_hides_passphrases_and_passwords() {
        let secret = test_password();
        let messages = [
            KeyMessage::Passphrase(secret.clone().into()),
            KeyMessage::Confirm(secret.clone().into()),
            KeyMessage::Password(secret.clone().into()),
            KeyMessage::PasswordLoaded(Ok(Some(secret.clone().into()))),
        ];
        for message in messages {
            let output = format!("{message:?}");
            assert!(!output.contains(&secret), "Debug output reveals a secret");
        }
    }

    fn dialog(folder: &Path) -> KeyGenDialog {
        KeyGenDialog {
            target: KeyTarget::Site,
            folder: folder.to_string_lossy().into_owned(),
            name: "hoplix_demo_ed25519".to_string(),
            comment: "demo@files.example.test".to_string(),
            passphrase: String::new(),
            confirm: String::new(),
            overwrite: false,
            can_copy: true,
            busy: false,
            error: None,
            generated: None,
            existing: Vec::new(),
        }
    }

    #[test]
    fn generator_dialogs_validate_their_input() {
        let folder =
            std::env::temp_dir().join(format!("hoplix-keygen-form-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut form = dialog(&folder);
        assert!(form.can_confirm());
        form.name = "a/b".to_string();
        assert!(!form.can_confirm());
        form.name = "hoplix_demo_ed25519".to_string();
        form.passphrase = test_password();
        assert!(!form.can_confirm());
        form.confirm = test_password();
        assert!(form.passphrases_differ());
        assert!(!form.can_confirm());
        form.confirm.clone_from(&form.passphrase);
        assert!(form.can_confirm());
        std::fs::create_dir_all(&folder).expect("creating failed");
        std::fs::write(folder.join("hoplix_demo_ed25519.pub"), "demo").expect("writing failed");
        assert!(form.can_confirm());
        form.find_existing_files();
        assert_eq!(form.existing_files().len(), 1);
        assert!(!form.can_confirm());
        form.overwrite = true;
        assert!(form.can_confirm());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn uploads_use_the_current_sign_in_unless_it_is_the_new_key() {
        let mut form = ConnectForm::default();
        assert_eq!(upload_sign_in(&form, "id.pub"), UploadSignIn::Password);
        form.method = AuthMethod::Agent;
        assert_eq!(upload_sign_in(&form, "id.pub"), UploadSignIn::Agent);
        form.method = AuthMethod::KeyFile;
        form.key_path = "missing_key".to_string();
        assert_eq!(upload_sign_in(&form, "id.pub"), UploadSignIn::Password);
        let existing = std::env::current_exe().expect("no executable");
        form.key_path = existing.to_string_lossy().into_owned();
        assert_eq!(
            upload_sign_in(&form, "id.pub"),
            UploadSignIn::KeyFile(form.key_path.clone())
        );
        let own = public_key_path(&existing);
        assert_eq!(
            upload_sign_in(&form, &own.to_string_lossy()),
            UploadSignIn::Password
        );
    }
}
