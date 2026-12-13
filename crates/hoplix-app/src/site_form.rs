use hoplix_core::{
    Bookmarks, ConnectionOptions, FileNameEncoding, FtpMode, MAX_SITE_TRANSFERS, SecretSlot, Site,
    normalize_folder, seconds_from_text, seconds_text,
};
use iced::widget::{combo_box, text_editor};

use crate::connect_form::{AuthMethod, ConnectForm, Field, FormError};
use crate::format::clean_path;
use crate::secret_text::SecretText;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteFormError {
    MissingName,
    Connection(FormError),
    InvalidTimeout,
    InvalidKeepalive,
    InvalidMaxTransfers,
    ActiveModeWithProxy,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteSecrets {
    pub main: Option<SecretText>,
    pub jump: Option<SecretText>,
    pub proxy: Option<SecretText>,
}

#[derive(Debug, Clone)]
pub enum SiteField {
    Name(String),
    Folder(String),
    GroupPicked(String),
    RemotePath(String),
    LocalPath(String),
    Notes(text_editor::Action),
    Connection(Field),
    Option(OptionField),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionField {
    Toggle,
    ConnectTimeout(String),
    Keepalive(String),
    FtpMode(FtpMode),
    ExternalIp(bool),
    Encoding(FileNameEncoding),
    MaxTransfers(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionsForm {
    pub open: bool,
    pub connect_timeout: String,
    pub keepalive: String,
    pub ftp_mode: FtpMode,
    pub ftp_external_ip: bool,
    pub ftp_encoding: FileNameEncoding,
    pub max_transfers: String,
}

#[derive(Debug, Default)]
pub struct SiteForm {
    pub id: String,
    pub is_new: bool,
    pub name: String,
    pub folder: String,
    pub groups: combo_box::State<String>,
    pub connection: ConnectForm,
    pub remote_path: String,
    pub local_path: String,
    pub notes: text_editor::Content,
    pub had_secret: bool,
    pub had_jump_secret: bool,
    pub had_proxy_secret: bool,
    saved_method: AuthMethod,
    saved_jump_method: AuthMethod,
    pub options: OptionsForm,
    pub invalid: Option<SiteFormError>,
}

impl SiteFormError {
    pub fn key(self) -> &'static str {
        match self {
            Self::MissingName => "sites.invalid.name",
            Self::Connection(error) => error.key(),
            Self::InvalidTimeout => "sites.invalid.timeout",
            Self::InvalidKeepalive => "sites.invalid.keepalive",
            Self::InvalidMaxTransfers => "sites.invalid.max_transfers",
            Self::ActiveModeWithProxy => "sites.invalid.active_proxy",
        }
    }
}

// Options

impl Default for OptionsForm {
    fn default() -> Self {
        Self::from_options(&ConnectionOptions::default(), None)
    }
}

impl OptionsForm {
    pub fn from_options(options: &ConnectionOptions, max_transfers: Option<usize>) -> Self {
        Self {
            open: false,
            connect_timeout: seconds_text(options.connect_timeout),
            keepalive: seconds_text(options.keepalive_interval),
            ftp_mode: options.ftp_mode,
            ftp_external_ip: options.ftp_external_ip,
            ftp_encoding: options.ftp_encoding,
            max_transfers: max_transfers
                .map(|count| count.to_string())
                .unwrap_or_default(),
        }
    }

    pub fn apply(&mut self, field: OptionField) {
        let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
        match field {
            OptionField::Toggle => self.open = !self.open,
            OptionField::ConnectTimeout(text) if digits(&text) => self.connect_timeout = text,
            OptionField::Keepalive(text) if digits(&text) => self.keepalive = text,
            OptionField::MaxTransfers(text) if digits(&text) => self.max_transfers = text,
            OptionField::ConnectTimeout(_)
            | OptionField::Keepalive(_)
            | OptionField::MaxTransfers(_) => {}
            OptionField::FtpMode(mode) => self.ftp_mode = mode,
            OptionField::ExternalIp(enabled) => self.ftp_external_ip = enabled,
            OptionField::Encoding(encoding) => self.ftp_encoding = encoding,
        }
    }

    pub fn to_options(&self) -> Result<(ConnectionOptions, Option<usize>), SiteFormError> {
        let connect_timeout =
            seconds_from_text(&self.connect_timeout).ok_or(SiteFormError::InvalidTimeout)?;
        let keepalive_interval =
            seconds_from_text(&self.keepalive).ok_or(SiteFormError::InvalidKeepalive)?;
        let max_transfers = match self.max_transfers.trim() {
            "" => None,
            text => Some(
                text.parse::<usize>()
                    .ok()
                    .filter(|count| (1..=MAX_SITE_TRANSFERS).contains(count))
                    .ok_or(SiteFormError::InvalidMaxTransfers)?,
            ),
        };
        let options = ConnectionOptions {
            connect_timeout,
            keepalive_interval,
            ftp_mode: self.ftp_mode,
            ftp_external_ip: self.ftp_external_ip,
            ftp_encoding: self.ftp_encoding,
            base_path: String::new(),
        };
        Ok((options, max_transfers))
    }

    pub fn is_default(&self) -> bool {
        self.to_options()
            .is_ok_and(|(options, max)| options == ConnectionOptions::default() && max.is_none())
    }
}

// Construction

impl SiteForm {
    pub fn edit(site: &Site) -> Self {
        let mut connection = ConnectForm::default();
        connection.fill_from_site(site);
        let saved_method = connection.effective_method();
        let saved_jump_method = connection.jump.method;
        Self {
            id: site.id.clone(),
            is_new: false,
            name: site.name.clone(),
            folder: site.folder.clone(),
            groups: combo_box::State::default(),
            connection,
            remote_path: site.remote_path.clone(),
            local_path: site.local_path.clone(),
            notes: text_editor::Content::with_text(&site.notes),
            had_secret: site.save_secrets,
            had_jump_secret: site.jump.as_ref().is_some_and(|jump| jump.save_secret),
            had_proxy_secret: site.proxy.as_ref().is_some_and(|proxy| proxy.save_secret),
            saved_method,
            saved_jump_method,
            options: OptionsForm::from_options(&site.options, site.max_transfers),
            invalid: None,
        }
    }

    pub fn create(site: &Site) -> Self {
        Self {
            is_new: true,
            ..Self::edit(site)
        }
    }

    pub fn from_connection(site: &Site, connection: &ConnectForm) -> Self {
        let mut form = Self::create(site);
        form.connection = ConnectForm {
            connecting: false,
            error: None,
            invalid: None,
            site: Some(site.id.clone()),
            ..connection.clone()
        };
        form
    }

    pub fn with_groups(mut self, groups: Vec<String>) -> Self {
        let current = normalize_folder(&self.folder);
        let selection = Some(current).filter(|group| !group.is_empty());
        self.groups = combo_box::State::with_selection(groups, selection.as_ref());
        self
    }

    // Editing

    pub fn apply(&mut self, field: SiteField) {
        match field {
            SiteField::Name(name) => self.name = name,
            SiteField::Folder(folder) => self.folder = folder,
            SiteField::GroupPicked(group) => {
                let groups = self.groups.options().to_vec();
                self.groups = combo_box::State::with_selection(groups, Some(&group));
                self.folder = group;
            }
            SiteField::RemotePath(path) => self.remote_path = path,
            SiteField::LocalPath(path) => self.local_path = path,
            SiteField::Notes(action) => self.notes.perform(action),
            SiteField::Connection(field) => self.connection.apply(field),
            SiteField::Option(field) => self.options.apply(field),
        }
        self.invalid = None;
    }

    pub fn forget_saved(&mut self, slot: SecretSlot) {
        match slot {
            SecretSlot::Site => {
                self.had_secret = false;
                self.connection.save_password = false;
            }
            SecretSlot::Jump(_) => {
                self.had_jump_secret = false;
                self.connection.jump.save_password = false;
            }
            SecretSlot::Proxy => {
                self.had_proxy_secret = false;
                self.connection.proxy.save_password = false;
            }
        }
    }

    pub fn reveal_invalid(&mut self, invalid: SiteFormError) {
        let advanced = match invalid {
            SiteFormError::Connection(error) => error.is_route(),
            SiteFormError::MissingName => false,
            SiteFormError::InvalidTimeout
            | SiteFormError::InvalidKeepalive
            | SiteFormError::InvalidMaxTransfers
            | SiteFormError::ActiveModeWithProxy => true,
        };
        if advanced {
            self.options.open = true;
        }
        self.invalid = Some(invalid);
    }

    // Saved secrets

    pub fn keeps_saved_secret(&self) -> bool {
        self.had_secret && self.connection.save_password && !self.switched_secret()
    }

    pub fn keeps_saved_jump_secret(&self) -> bool {
        self.had_jump_secret
            && self.connection.jump.save_password
            && self.connection.uses_jump()
            && !self.switched_jump_secret()
    }

    pub fn keeps_saved_proxy_secret(&self) -> bool {
        self.had_proxy_secret
            && self.connection.proxy.save_password
            && self.connection.proxy.uses_secret()
    }

    // Password and key passphrase share one stored secret, so a secret saved for one
    // sign-in method must never be offered or sent for the other.
    fn switched_secret(&self) -> bool {
        self.had_secret && self.connection.effective_method() != self.saved_method
    }

    fn switched_jump_secret(&self) -> bool {
        self.had_jump_secret && self.connection.jump.method != self.saved_jump_method
    }

    // Validation

    pub fn to_site(&self) -> Result<(Site, SiteSecrets), SiteFormError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(SiteFormError::MissingName);
        }
        let params = self
            .connection
            .to_params()
            .map_err(SiteFormError::Connection)?;
        let jump = self
            .connection
            .jump_settings()
            .map_err(SiteFormError::Connection)?;
        let proxy = self
            .connection
            .proxy_settings()
            .map_err(SiteFormError::Connection)?;
        let (mut options, max_transfers) = self.options.to_options()?;
        options.base_path = self.connection.effective_base_path();
        if proxy.is_some() && params.protocol.is_ftp() && options.ftp_mode == FtpMode::Active {
            return Err(SiteFormError::ActiveModeWithProxy);
        }
        let notes = self.notes.text();
        let mut site = Site {
            id: self.id.clone(),
            name: name.to_string(),
            folder: normalize_folder(&self.folder),
            protocol: params.protocol,
            host: params.host,
            port: params.port,
            username: params.username,
            auth: self.connection.site_auth(),
            key_path: clean_path(&self.connection.key_path).to_string(),
            remote_path: self.remote_path.trim().to_string(),
            local_path: clean_path(&self.local_path).to_string(),
            notes: notes.trim_end().to_string(),
            save_secrets: self.connection.save_password && self.connection.uses_secret(),
            options,
            max_transfers,
            jump,
            proxy,
            bookmarks: Bookmarks::default(),
        };
        let filled =
            |secret: &str| Some(SecretText::from(secret)).filter(|secret| !secret.is_empty());
        let secrets = SiteSecrets {
            main: filled(self.connection.secret()),
            jump: site
                .jump
                .as_ref()
                .and_then(|_| filled(self.connection.jump.secret())),
            proxy: site
                .proxy
                .as_ref()
                .filter(|proxy| proxy.uses_secret())
                .and_then(|_| filled(&self.connection.proxy.password)),
        };
        // Without a new secret the old one is forgotten: it stays in a locked vault until
        // the next unlock, so only an unsaved name keeps it from being loaded.
        if self.switched_secret() && secrets.main.is_none() {
            site.save_secrets = false;
        }
        if self.switched_jump_secret()
            && secrets.jump.is_none()
            && let Some(jump) = &mut site.jump
        {
            jump.save_secret = false;
        }
        Ok((site, secrets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_tests::test_password;
    use hoplix_core::{FileNameEncoding, FtpMode};
    use hoplix_core::{Protocol, SiteAuth};

    fn site() -> Site {
        Site {
            host: "files.example.test".to_string(),
            username: "demo".to_string(),
            folder: "Work".to_string(),
            remote_path: "/srv".to_string(),
            notes: "first\nsecond".to_string(),
            save_secrets: true,
            ..Site::new("Web")
        }
    }

    #[test]
    fn editing_keeps_the_site_and_reports_the_secret() {
        let original = site();
        let mut form = SiteForm::edit(&original);
        assert!(!form.is_new && form.had_secret);
        let (saved, secret) = form.to_site().expect("valid");
        assert_eq!(saved, original);
        assert_eq!(secret, SiteSecrets::default());

        form.apply(SiteField::Name("  Web 2 ".to_string()));
        form.apply(SiteField::Folder(" Work / Clients ".to_string()));
        let password = test_password();
        form.apply(SiteField::Connection(Field::Password(
            password.clone().into(),
        )));
        let (saved, secret) = form.to_site().expect("valid");
        assert_eq!(saved.name, "Web 2");
        assert_eq!(saved.folder, "Work/Clients");
        assert_eq!(secret.main, Some(password.into()));
    }

    #[test]
    fn key_files_store_the_passphrase_as_secret() {
        let mut form = SiteForm::create(&site());
        assert!(form.is_new);
        form.apply(SiteField::Connection(Field::Method(AuthMethod::KeyFile)));
        assert_eq!(
            form.to_site().map(|_| ()),
            Err(SiteFormError::Connection(FormError::MissingKey))
        );
        form.apply(SiteField::Connection(Field::KeyPath(
            "\"C:\\id\"".to_string(),
        )));
        let passphrase = test_password();
        form.apply(SiteField::Connection(Field::Passphrase(
            passphrase.clone().into(),
        )));
        let (saved, secret) = form.to_site().expect("valid");
        assert_eq!(saved.auth, SiteAuth::KeyFile);
        assert_eq!(saved.key_path, "C:\\id");
        assert_eq!(secret.main, Some(passphrase.into()));
    }

    #[test]
    fn switching_the_sign_in_method_forgets_the_saved_secret() {
        let key_site = Site {
            auth: SiteAuth::KeyFile,
            key_path: "C:\\id".to_string(),
            ..site()
        };
        let mut form = SiteForm::edit(&key_site);
        assert!(form.keeps_saved_secret());
        form.apply(SiteField::Connection(Field::Method(AuthMethod::Password)));
        assert!(!form.keeps_saved_secret());
        let (saved, secrets) = form.to_site().expect("valid");
        assert!(!saved.save_secrets);
        assert!(saved.saved_secret_names().is_empty());
        assert_eq!(secrets.main, None);

        form.apply(SiteField::Connection(Field::Method(AuthMethod::KeyFile)));
        assert!(form.keeps_saved_secret());
        assert!(form.to_site().expect("valid").0.save_secrets);

        form.apply(SiteField::Connection(Field::Protocol(Protocol::Ftp)));
        assert!(!form.keeps_saved_secret());
        assert!(!form.to_site().expect("valid").0.save_secrets);
        let password = test_password();
        form.apply(SiteField::Connection(Field::Password(
            password.clone().into(),
        )));
        let (saved, secrets) = form.to_site().expect("valid");
        assert!(saved.save_secrets);
        assert_eq!(secrets.main, Some(password.into()));

        let mut form = SiteForm::edit(&site());
        form.apply(SiteField::Connection(Field::Protocol(Protocol::WebDavs)));
        assert!(form.keeps_saved_secret());
        form.apply(SiteField::Connection(Field::SavePassword(false)));
        assert!(!form.keeps_saved_secret());
    }

    #[test]
    fn switching_the_jump_sign_in_forgets_its_saved_secret() {
        use crate::route_form::{JumpField, ProxyField};
        use hoplix_core::{ProxyKind, SiteJump, SiteProxy};

        let routed = Site {
            jump: Some(SiteJump {
                host: "bastion.test".to_string(),
                port: 22,
                username: "hop".to_string(),
                save_secret: true,
                ..SiteJump::default()
            }),
            proxy: Some(SiteProxy {
                kind: ProxyKind::Http,
                host: "proxy.test".to_string(),
                port: 8080,
                username: "me".to_string(),
                save_secret: true,
            }),
            ..site()
        };
        let mut form = SiteForm::edit(&routed);
        assert!(form.keeps_saved_jump_secret() && form.keeps_saved_proxy_secret());
        form.apply(SiteField::Connection(Field::Jump(JumpField::Method(
            AuthMethod::KeyFile,
        ))));
        form.apply(SiteField::Connection(Field::Jump(JumpField::KeyPath(
            "C:\\hop".to_string(),
        ))));
        assert!(!form.keeps_saved_jump_secret());
        let (saved, _) = form.to_site().expect("valid");
        assert!(!saved.jump.as_ref().expect("jump").save_secret);
        assert!(saved.proxy.as_ref().expect("proxy").save_secret);
        assert!(saved.save_secrets);

        let passphrase = test_password();
        form.apply(SiteField::Connection(Field::Jump(JumpField::Passphrase(
            passphrase.clone().into(),
        ))));
        let (saved, secrets) = form.to_site().expect("valid");
        assert!(saved.jump.expect("jump").save_secret);
        assert_eq!(secrets.jump, Some(passphrase.into()));

        form.apply(SiteField::Connection(Field::Proxy(
            ProxyField::SavePassword(false),
        )));
        assert!(!form.keeps_saved_proxy_secret());
        form.apply(SiteField::Connection(Field::Protocol(Protocol::Ftp)));
        assert!(!form.keeps_saved_jump_secret());
    }

    #[test]
    fn debug_output_hides_every_secret() {
        let passwords: Vec<String> = (0..3).map(|_| test_password()).collect();
        let secrets = SiteSecrets {
            main: Some(passwords[0].clone().into()),
            jump: Some(passwords[1].clone().into()),
            proxy: Some(passwords[2].clone().into()),
        };
        let output = format!("{secrets:?}");
        for password in &passwords {
            assert!(!output.contains(password), "Debug output reveals a secret");
        }
    }

    #[test]
    fn invalid_forms_are_reported() {
        let mut form = SiteForm::create(&site());
        form.apply(SiteField::Name(" ".to_string()));
        assert_eq!(form.to_site().map(|_| ()), Err(SiteFormError::MissingName));
        form.apply(SiteField::Name("x".to_string()));
        form.apply(SiteField::Connection(Field::Host(String::new())));
        assert_eq!(
            form.to_site().map(|_| ()),
            Err(SiteFormError::Connection(FormError::MissingHost))
        );
    }

    #[test]
    fn advanced_options_are_validated_and_saved() {
        let original = site();
        let mut form = SiteForm::edit(&original);
        assert!(form.options.is_default());
        assert!(form.options.ftp_external_ip);
        form.apply(SiteField::Option(OptionField::ConnectTimeout(
            "45".to_string(),
        )));
        form.apply(SiteField::Option(OptionField::Keepalive("x".to_string())));
        assert_eq!(form.options.keepalive, "");
        form.apply(SiteField::Option(OptionField::Keepalive("15".to_string())));
        form.apply(SiteField::Option(OptionField::FtpMode(FtpMode::Active)));
        form.apply(SiteField::Option(OptionField::ExternalIp(false)));
        form.apply(SiteField::Option(OptionField::Encoding(
            FileNameEncoding::Windows1252,
        )));
        form.apply(SiteField::Option(OptionField::MaxTransfers(
            "3".to_string(),
        )));
        let (saved, _) = form.to_site().expect("valid");
        assert_eq!(
            saved.options.connect_timeout,
            Some(std::time::Duration::from_secs(45))
        );
        assert_eq!(
            saved.options.keepalive_interval,
            Some(std::time::Duration::from_secs(15))
        );
        assert_eq!(saved.options.ftp_mode, FtpMode::Active);
        assert!(!saved.options.ftp_external_ip);
        assert_eq!(saved.options.ftp_encoding, FileNameEncoding::Windows1252);
        assert_eq!(saved.max_transfers, Some(3));
        assert_eq!(SiteForm::edit(&saved).options.max_transfers, "3");

        form.apply(SiteField::Option(OptionField::MaxTransfers(
            "9".to_string(),
        )));
        assert_eq!(
            form.to_site().map(|_| ()),
            Err(SiteFormError::InvalidMaxTransfers)
        );
        form.apply(SiteField::Option(OptionField::MaxTransfers(String::new())));
        form.apply(SiteField::Option(OptionField::ConnectTimeout(
            "4000".to_string(),
        )));
        assert_eq!(
            form.to_site().map(|_| ()),
            Err(SiteFormError::InvalidTimeout)
        );
        form.options.open = false;
        form.reveal_invalid(SiteFormError::InvalidTimeout);
        assert!(form.options.open);
        form.apply(SiteField::Option(OptionField::ConnectTimeout(
            "0".to_string(),
        )));
        let (saved, _) = form.to_site().expect("valid");
        assert_eq!(saved.options.connect_timeout, None);
        assert_eq!(saved.max_transfers, None);
    }

    #[test]
    fn jump_hosts_and_proxies_become_part_of_the_site() {
        use crate::route_form::{JumpField, ProxyField};
        use hoplix_core::ProxyKind;

        let mut form = SiteForm::edit(&site());
        form.apply(SiteField::Connection(Field::Method(AuthMethod::Agent)));
        form.apply(SiteField::Connection(Field::Jump(JumpField::Enabled(true))));
        form.options.open = false;
        let invalid = form.to_site().map(|_| ()).expect_err("jump host is empty");
        assert_eq!(
            invalid,
            SiteFormError::Connection(FormError::MissingJumpHost)
        );
        form.reveal_invalid(invalid);
        assert!(form.options.open);
        form.apply(SiteField::Connection(Field::Jump(JumpField::Host(
            "bastion.test".to_string(),
        ))));
        form.apply(SiteField::Connection(Field::Jump(JumpField::Username(
            "hop".to_string(),
        ))));
        let jump_password = test_password();
        form.apply(SiteField::Connection(Field::Jump(JumpField::Password(
            jump_password.clone().into(),
        ))));
        form.apply(SiteField::Connection(Field::Jump(JumpField::SavePassword(
            true,
        ))));
        form.apply(SiteField::Connection(Field::Proxy(ProxyField::Kind(Some(
            ProxyKind::Socks5,
        )))));
        form.apply(SiteField::Connection(Field::Proxy(ProxyField::Host(
            "proxy.test".to_string(),
        ))));
        let proxy_password = test_password();
        form.apply(SiteField::Connection(Field::Proxy(ProxyField::Password(
            proxy_password.clone().into(),
        ))));
        let (saved, secrets) = form.to_site().expect("valid");
        assert_eq!(saved.auth, SiteAuth::Agent);
        assert!(!saved.save_secrets);
        assert!(saved.jump.as_ref().is_some_and(|jump| jump.save_secret));
        assert_eq!(saved.proxy.as_ref().map(|proxy| proxy.port), Some(1080));
        assert_eq!(secrets.main, None);
        assert_eq!(secrets.jump, Some(jump_password.into()));
        assert_eq!(secrets.proxy, None);
        form.apply(SiteField::Connection(Field::Proxy(ProxyField::Username(
            "me".to_string(),
        ))));
        assert_eq!(
            form.to_site().expect("valid").1.proxy,
            Some(proxy_password.into())
        );
        let edited = SiteForm::edit(&saved);
        assert!(edited.had_jump_secret && !edited.had_proxy_secret);
        assert!(edited.connection.advanced_open);

        form.apply(SiteField::Connection(Field::Protocol(
            hoplix_core::Protocol::Ftp,
        )));
        form.apply(SiteField::Option(OptionField::FtpMode(FtpMode::Active)));
        assert_eq!(
            form.to_site().map(|_| ()),
            Err(SiteFormError::ActiveModeWithProxy)
        );
        form.apply(SiteField::Option(OptionField::FtpMode(FtpMode::Passive)));
        let (saved, _) = form.to_site().expect("valid");
        assert_eq!(saved.jump, None);
        assert!(saved.proxy.is_some());
    }

    #[test]
    fn connect_forms_become_new_sites() {
        let mut connection = ConnectForm::default();
        connection.apply(Field::Protocol(hoplix_core::Protocol::FtpsExplicit));
        connection.apply(Field::Host("ftp.example.test".to_string()));
        connection.apply(Field::Username("demo".to_string()));
        let password = test_password();
        connection.apply(Field::Password(password.clone().into()));
        connection.apply(Field::SavePassword(true));
        let target = Site::new("ftp.example.test");
        let form = SiteForm::from_connection(&target, &connection);
        let (saved, secret) = form.to_site().expect("valid");
        assert_eq!(saved.id, target.id);
        assert_eq!(saved.protocol, hoplix_core::Protocol::FtpsExplicit);
        assert_eq!(saved.port, 21);
        assert!(saved.save_secrets);
        assert_eq!(secret.main, Some(password.into()));
    }

    #[test]
    fn webdav_sites_keep_their_base_path() {
        let mut form = SiteForm::create(&Site::new("Cloud"));
        form.apply(SiteField::Name("Cloud".to_string()));
        form.apply(SiteField::Connection(Field::Protocol(Protocol::WebDavs)));
        form.apply(SiteField::Connection(Field::Host(
            "cloud.example.test".to_string(),
        )));
        form.apply(SiteField::Connection(Field::Username("demo".to_string())));
        form.apply(SiteField::Connection(Field::BasePath(
            " /remote.php/dav/files/demo/ ".to_string(),
        )));
        form.apply(SiteField::Option(OptionField::FtpMode(FtpMode::Active)));
        form.apply(SiteField::Connection(Field::Proxy(
            crate::route_form::ProxyField::Kind(Some(hoplix_core::ProxyKind::Http)),
        )));
        form.apply(SiteField::Connection(Field::Proxy(
            crate::route_form::ProxyField::Host("proxy.test".to_string()),
        )));
        let (saved, _) = form.to_site().expect("valid");
        assert_eq!(saved.port, 443);
        assert_eq!(saved.options.base_path, "/remote.php/dav/files/demo/");
        assert_eq!(
            SiteForm::edit(&saved).connection.base_path,
            "/remote.php/dav/files/demo/"
        );

        form.apply(SiteField::Connection(Field::Protocol(Protocol::Sftp)));
        form.apply(SiteField::Option(OptionField::FtpMode(FtpMode::Passive)));
        let (saved, _) = form.to_site().expect("valid");
        assert_eq!(saved.options.base_path, "");
    }
}
