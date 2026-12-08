use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use hoplix_core::update::{self, Version};

use crate::accent::Accent;
use crate::preview::DEFAULT_LIMIT_MIB;
use crate::shortcuts::{self, Keymap};
use hoplix_core::{
    ChecksumMode, DEFAULT_HISTORY_LIMIT, DEFAULT_PARALLELISM, DEFAULT_RETRIES, DEFAULT_RETRY_DELAY,
    MAX_HISTORY_LIMIT, PORTABLE_KEYRING_SETTING, RetryPolicy, SpeedLimits, key_value,
    write_atomically,
};

// Constants

pub(crate) const FILE_NAME: &str = hoplix_core::SETTINGS_FILE;
const SAME_AS_TOTAL: &str = "same";
const ON: &str = "on";
const OFF: &str = "off";
pub const MAX_PARALLEL_TRANSFERS: usize = 8;
pub const MAX_RETRY_ATTEMPTS: u32 = 10;
pub const MIN_RETRY_DELAY: u32 = 1;
pub const MAX_RETRY_DELAY: u32 = 60;
pub const MAX_SPEED_LIMIT: u32 = 1_000_000;
pub const MAX_PREVIEW_LIMIT: u32 = 1024;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Modern,
    Classic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RateUnit {
    KiB,
    #[default]
    MiB,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpeedLimit {
    pub amount: u32,
    pub unit: RateUnit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub theme: ThemePreference,
    pub accent: Accent,
    pub language: Option<String>,
    pub layout: Layout,
    pub parallel_transfers: usize,
    pub parallel_downloads: Option<usize>,
    pub parallel_uploads: Option<usize>,
    pub download_limit: SpeedLimit,
    pub upload_limit: SpeedLimit,
    pub retry_attempts: u32,
    pub retry_delay: u32,
    pub auto_reconnect: bool,
    pub remember_recent: bool,
    pub restore_transfers: bool,
    pub checksum: ChecksumMode,
    pub history_enabled: bool,
    pub history_limit: usize,
    pub editor: String,
    pub upload_changes_automatically: bool,
    pub update_check: bool,
    pub update_last_check: Option<u64>,
    pub update_notified_version: Option<String>,
    pub update_latest_version: Option<String>,
    pub update_latest_url: Option<String>,
    pub preview_limit: u32,
    pub show_permissions: bool,
    pub show_owner: bool,
    pub portable_keyring: bool,
    pub shortcuts: Keymap,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::default(),
            accent: Accent::default(),
            language: None,
            layout: Layout::default(),
            parallel_transfers: DEFAULT_PARALLELISM,
            parallel_downloads: None,
            parallel_uploads: None,
            download_limit: SpeedLimit::default(),
            upload_limit: SpeedLimit::default(),
            retry_attempts: DEFAULT_RETRIES,
            retry_delay: u32::try_from(DEFAULT_RETRY_DELAY.as_secs()).unwrap_or(MIN_RETRY_DELAY),
            auto_reconnect: true,
            remember_recent: true,
            restore_transfers: true,
            checksum: ChecksumMode::WhenSupported,
            history_enabled: true,
            history_limit: DEFAULT_HISTORY_LIMIT,
            editor: String::new(),
            upload_changes_automatically: false,
            update_check: true,
            update_last_check: None,
            update_notified_version: None,
            update_latest_version: None,
            update_latest_url: None,
            preview_limit: DEFAULT_LIMIT_MIB,
            show_permissions: false,
            show_owner: false,
            portable_keyring: false,
            shortcuts: Keymap::default(),
        }
    }
}

impl ThemePreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

impl Layout {
    pub const ALL: [Self; 2] = [Self::Modern, Self::Classic];

    pub fn pane_count(self) -> usize {
        match self {
            Self::Modern => 1,
            Self::Classic => 2,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Modern => "modern",
            Self::Classic => "classic",
        }
    }
}

impl RateUnit {
    pub const ALL: [Self; 2] = [Self::KiB, Self::MiB];

    pub fn bytes(self) -> u64 {
        match self {
            Self::KiB => 1024,
            Self::MiB => 1024 * 1024,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::KiB => "kib",
            Self::MiB => "mib",
        }
    }
}

impl SpeedLimit {
    pub fn bytes_per_second(self) -> Option<u64> {
        Some(u64::from(self.amount) * self.unit.bytes()).filter(|rate| *rate > 0)
    }
}

// Transfers

impl Settings {
    pub fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            attempts: self.retry_attempts,
            delay: Duration::from_secs(u64::from(self.retry_delay)),
        }
    }

    pub fn speed_limits(&self) -> SpeedLimits {
        SpeedLimits {
            download: self.download_limit.bytes_per_second(),
            upload: self.upload_limit.bytes_per_second(),
        }
    }
}

// Serialization

fn parse_in<T: std::str::FromStr + PartialOrd>(value: &str, range: (T, T)) -> Option<T> {
    value
        .parse::<T>()
        .ok()
        .filter(|number| *number >= range.0 && *number <= range.1)
}

fn parse_direction_limit(value: &str) -> Option<Option<usize>> {
    if value == SAME_AS_TOTAL {
        return Some(None);
    }
    parse_in(value, (1, MAX_PARALLEL_TRANSFERS)).map(Some)
}

fn parse_version(value: &str) -> Option<String> {
    Version::parse(value).map(|version| version.to_string())
}

fn optional_text(value: Option<&String>) -> String {
    value.cloned().unwrap_or_default()
}

fn direction_limit_text(limit: Option<usize>) -> String {
    limit.map_or_else(|| SAME_AS_TOTAL.to_string(), |count| count.to_string())
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (key, value) in key_value::parse(text) {
            match key.as_str() {
                "theme" => {
                    if let Some(theme) = ThemePreference::ALL.into_iter().find(|t| t.key() == value)
                    {
                        settings.theme = theme;
                    }
                }
                "accent" => match Accent::parse(&value) {
                    Some(accent) => settings.accent = accent,
                    None => eprintln!("hoplix: unknown accent {value:?}, using the default"),
                },
                "language" => settings.language = Some(value).filter(|code| !code.is_empty()),
                "layout" => {
                    if let Some(layout) = Layout::ALL.into_iter().find(|l| l.key() == value) {
                        settings.layout = layout;
                    }
                }
                "parallel_transfers" => {
                    if let Some(count) = parse_in(&value, (1, MAX_PARALLEL_TRANSFERS)) {
                        settings.parallel_transfers = count;
                    }
                }
                "parallel_downloads" => {
                    if let Some(limit) = parse_direction_limit(&value) {
                        settings.parallel_downloads = limit;
                    }
                }
                "parallel_uploads" => {
                    if let Some(limit) = parse_direction_limit(&value) {
                        settings.parallel_uploads = limit;
                    }
                }
                "download_limit" => {
                    if let Some(amount) = parse_in(&value, (0, MAX_SPEED_LIMIT)) {
                        settings.download_limit.amount = amount;
                    }
                }
                "download_limit_unit" => {
                    if let Some(unit) = RateUnit::ALL.into_iter().find(|u| u.key() == value) {
                        settings.download_limit.unit = unit;
                    }
                }
                "upload_limit" => {
                    if let Some(amount) = parse_in(&value, (0, MAX_SPEED_LIMIT)) {
                        settings.upload_limit.amount = amount;
                    }
                }
                "upload_limit_unit" => {
                    if let Some(unit) = RateUnit::ALL.into_iter().find(|u| u.key() == value) {
                        settings.upload_limit.unit = unit;
                    }
                }
                "retry_attempts" => {
                    if let Some(attempts) = parse_in(&value, (0, MAX_RETRY_ATTEMPTS)) {
                        settings.retry_attempts = attempts;
                    }
                }
                "retry_delay" => {
                    if let Some(seconds) = parse_in(&value, (MIN_RETRY_DELAY, MAX_RETRY_DELAY)) {
                        settings.retry_delay = seconds;
                    }
                }
                "reconnect_automatically" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.auto_reconnect = enabled;
                    }
                }
                "remember_recent_connections" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.remember_recent = enabled;
                    }
                }
                "restore_unfinished_transfers" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.restore_transfers = enabled;
                    }
                }
                "verify_checksums" => {
                    if let Some(mode) = ChecksumMode::from_key(&value) {
                        settings.checksum = mode;
                    }
                }
                "transfer_history" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.history_enabled = enabled;
                    }
                }
                "transfer_history_limit" => {
                    if let Some(limit) = parse_in(&value, (1, MAX_HISTORY_LIMIT)) {
                        settings.history_limit = limit;
                    }
                }
                "editor" => settings.editor = value,
                "upload_changes_automatically" => {
                    settings.upload_changes_automatically = value == "true";
                }
                "update_check" => match value.as_str() {
                    ON => settings.update_check = true,
                    OFF => settings.update_check = false,
                    _ => {}
                },
                "update_last_check" => settings.update_last_check = value.parse().ok(),
                "update_notified_version" => {
                    settings.update_notified_version = parse_version(&value);
                }
                "update_latest_version" => settings.update_latest_version = parse_version(&value),
                "update_latest_url" => {
                    settings.update_latest_url =
                        Some(value).filter(|url| update::is_release_page(url));
                }
                "preview_limit_mib" => {
                    if let Some(limit) = parse_in(&value, (0, MAX_PREVIEW_LIMIT)) {
                        settings.preview_limit = limit;
                    }
                }
                "column_permissions" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.show_permissions = enabled;
                    }
                }
                "column_owner" => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.show_owner = enabled;
                    }
                }
                PORTABLE_KEYRING_SETTING => {
                    if let Ok(enabled) = value.parse::<bool>() {
                        settings.portable_keyring = enabled;
                    }
                }
                key => {
                    if let Some(id) = key.strip_prefix(shortcuts::SETTING_PREFIX)
                        && let Err(error) = settings.shortcuts.load_entry(id, &value)
                    {
                        eprintln!("hoplix: ignoring {key} in {FILE_NAME}: {error}");
                    }
                }
            }
        }
        settings.shortcuts = settings.shortcuts.without_duplicates();
        settings
    }

    pub fn to_text(&self) -> String {
        let mut text = key_value::write(&[
            ("theme", self.theme.key().to_string()),
            ("accent", self.accent.key()),
            ("language", self.language.clone().unwrap_or_default()),
            ("layout", self.layout.key().to_string()),
            ("parallel_transfers", self.parallel_transfers.to_string()),
            (
                "parallel_downloads",
                direction_limit_text(self.parallel_downloads),
            ),
            (
                "parallel_uploads",
                direction_limit_text(self.parallel_uploads),
            ),
            ("download_limit", self.download_limit.amount.to_string()),
            (
                "download_limit_unit",
                self.download_limit.unit.key().to_string(),
            ),
            ("upload_limit", self.upload_limit.amount.to_string()),
            (
                "upload_limit_unit",
                self.upload_limit.unit.key().to_string(),
            ),
            ("retry_attempts", self.retry_attempts.to_string()),
            ("retry_delay", self.retry_delay.to_string()),
            ("reconnect_automatically", self.auto_reconnect.to_string()),
            (
                "remember_recent_connections",
                self.remember_recent.to_string(),
            ),
            (
                "restore_unfinished_transfers",
                self.restore_transfers.to_string(),
            ),
            ("verify_checksums", self.checksum.key().to_string()),
            ("transfer_history", self.history_enabled.to_string()),
            ("transfer_history_limit", self.history_limit.to_string()),
            ("editor", self.editor.clone()),
            (
                "upload_changes_automatically",
                self.upload_changes_automatically.to_string(),
            ),
            (
                "update_check",
                (if self.update_check { ON } else { OFF }).to_string(),
            ),
            (
                "update_last_check",
                self.update_last_check
                    .map(|seconds| seconds.to_string())
                    .unwrap_or_default(),
            ),
            (
                "update_notified_version",
                optional_text(self.update_notified_version.as_ref()),
            ),
            (
                "update_latest_version",
                optional_text(self.update_latest_version.as_ref()),
            ),
            (
                "update_latest_url",
                optional_text(self.update_latest_url.as_ref()),
            ),
            ("preview_limit_mib", self.preview_limit.to_string()),
            ("column_permissions", self.show_permissions.to_string()),
            ("column_owner", self.show_owner.to_string()),
            (PORTABLE_KEYRING_SETTING, self.portable_keyring.to_string()),
        ]);
        let shortcuts = self.shortcuts.entries();
        let pairs: Vec<(&str, String)> = shortcuts
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();
        text.push_str(&key_value::write(&pairs));
        text
    }

    // Storage

    #[cfg(test)]
    pub fn load(directory: Option<&Path>) -> Self {
        Self::read(directory).unwrap_or_default()
    }

    pub fn read(directory: Option<&Path>) -> io::Result<Self> {
        let Some(directory) = directory else {
            return Ok(Self::default());
        };
        match fs::read_to_string(directory.join(FILE_NAME)) {
            Ok(text) => Ok(Self::parse(&text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        write_atomically(&directory.join(FILE_NAME), self.to_text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let settings = Settings {
            theme: ThemePreference::Dark,
            accent: Accent::Custom(crate::accent::Rgb::from_u32(0x3366CC)),
            language: Some("de".to_string()),
            layout: Layout::Classic,
            parallel_transfers: 4,
            parallel_downloads: Some(3),
            parallel_uploads: None,
            download_limit: SpeedLimit {
                amount: 2,
                unit: RateUnit::MiB,
            },
            upload_limit: SpeedLimit {
                amount: 512,
                unit: RateUnit::KiB,
            },
            retry_attempts: 0,
            retry_delay: 30,
            auto_reconnect: false,
            remember_recent: false,
            restore_transfers: false,
            checksum: ChecksumMode::Off,
            history_enabled: false,
            history_limit: 42,
            editor: r#"C:\Tools\My Editor = "new".exe"#.to_string(),
            upload_changes_automatically: true,
            update_check: false,
            update_last_check: Some(1_790_000_000),
            update_notified_version: Some("1.0.0-beta.1".to_string()),
            update_latest_version: Some("1.0.0".to_string()),
            update_latest_url: Some(
                concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/tag/v1.0.0").to_string(),
            ),
            preview_limit: 0,
            show_permissions: true,
            show_owner: true,
            portable_keyring: true,
            shortcuts: Keymap::default(),
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        assert!(settings.to_text().contains("update_check = off"));
        assert!(settings.to_text().contains("accent = #3366cc"));
        let preset = Settings {
            accent: Accent::Preset(crate::accent::Preset::Teal),
            ..Settings::default()
        };
        assert!(preset.to_text().contains("accent = teal"));
        assert_eq!(Settings::parse(&preset.to_text()), preset);
    }

    #[test]
    fn unknown_values_keep_the_defaults() {
        let settings = Settings::parse(
            "theme = purple\nlayout = spiral\nlanguage =\nother = 1\nparallel_transfers = 99\n\
             parallel_downloads = 0\nparallel_uploads = many\ndownload_limit = -5\n\
             download_limit_unit = gib\nupload_limit = 99999999\nretry_attempts = 11\n\
             retry_delay = 0\nreconnect_automatically = maybe\nupdate_check = maybe\n\
             update_last_check = soon\nupdate_notified_version = new\n\
             remember_recent_connections = sometimes\n\
             restore_unfinished_transfers = perhaps\nverify_checksums = always\n\
             transfer_history = yes\ntransfer_history_limit = 0\n\
             update_latest_version = 1.0\nupdate_latest_url = https://example.com/\n\
             column_permissions = yes\ncolumn_owner = 1\nportable_keyring = maybe\n",
        );
        assert_eq!(settings, Settings::default());
        let settings =
            Settings::parse("retry_delay = 61\nretry_attempts = -1\npreview_limit_mib = 1025\n");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn missing_values_use_the_defaults() {
        let settings = Settings::parse("theme = dark\n");
        assert_eq!(settings.parallel_transfers, 2);
        assert_eq!(settings.parallel_downloads, None);
        assert_eq!(settings.retry_attempts, 3);
        assert_eq!(settings.retry_delay, 1);
        assert!(settings.auto_reconnect);
        assert!(settings.remember_recent);
        assert!(settings.restore_transfers);
        assert_eq!(settings.checksum, ChecksumMode::WhenSupported);
        assert!(settings.history_enabled);
        assert_eq!(settings.history_limit, 500);
        assert!(settings.update_check);
        assert_eq!(settings.update_last_check, None);
        assert_eq!(settings.speed_limits(), SpeedLimits::default());
    }

    #[test]
    fn limits_convert_to_the_queue() {
        let settings = Settings {
            download_limit: SpeedLimit {
                amount: 2,
                unit: RateUnit::MiB,
            },
            upload_limit: SpeedLimit {
                amount: 0,
                unit: RateUnit::KiB,
            },
            retry_attempts: 5,
            retry_delay: 4,
            ..Settings::default()
        };
        assert_eq!(
            settings.speed_limits(),
            SpeedLimits {
                download: Some(2 * 1024 * 1024),
                upload: None,
            }
        );
        assert_eq!(
            settings.retry_policy(),
            RetryPolicy {
                attempts: 5,
                delay: Duration::from_secs(4),
            }
        );
    }

    #[test]
    fn changed_shortcuts_are_stored_and_broken_ones_ignored() {
        let mut settings = Settings::default();
        let copy_path = crate::shortcuts::bindable_by_id("file.copy_path").expect("unknown id");
        let shortcut = crate::shortcuts::Shortcut::parse("Ctrl+Alt+C").expect("no shortcut");
        settings.shortcuts.assign(copy_path, vec![shortcut]);
        let text = settings.to_text();
        assert!(text.contains("shortcut.file.copy_path = Ctrl+Alt+C\n"));
        assert_eq!(text.matches("shortcut.").count(), 1);
        assert_eq!(Settings::parse(&text), settings);
        assert!(!Settings::default().to_text().contains("shortcut."));

        let parsed = Settings::parse(
            "shortcut.file.rename = Ctrl+Nonsense\nshortcut.nothing = F9\n\
             shortcut.file.delete = F6, F7, F8\nshortcut.folder.compare =\n",
        );
        let compare = crate::shortcuts::bindable_by_id("folder.compare").expect("unknown id");
        assert!(parsed.shortcuts.bindings(compare).is_empty());
        let rename = crate::shortcuts::bindable_by_id("file.rename").expect("unknown id");
        assert_eq!(parsed.shortcuts.bindings(rename), rename.defaults);
        assert_eq!(parsed.shortcuts.entries().len(), 1);
    }

    #[test]
    fn layouts_know_their_pane_count() {
        assert_eq!(Layout::Modern.pane_count(), 1);
        assert_eq!(Layout::Classic.pane_count(), 2);
    }
}
