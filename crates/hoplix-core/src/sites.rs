use std::collections::HashSet;
use std::io;
use std::path::Path;

use aws_lc_rs::rand::{SecureRandom, SystemRandom};

use crate::key_value::{self, Section};
use crate::options::{self, ConnectionOptions, FileNameEncoding, FtpMode};
use crate::storage::{read_if_present, write_atomically};
use crate::{
    ANONYMOUS_USER, Bookmarks, ConnectionParams, Protocol, Route, SiteJump, SiteProxy,
    jump_secret_name, proxy_secret_name, secret_name,
};

// Constants

pub const SITES_FILE: &str = "sites.conf";
const SITE_SECTION: &str = "site";
const ID_BYTES: usize = 8;
const RETIRED_PROTOCOLS: [&str; 1] = ["s3"];
pub const MAX_SITE_TRANSFERS: usize = 8;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SiteAuth {
    #[default]
    Password,
    KeyFile,
    Agent,
    Anonymous,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: SiteAuth,
    pub key_path: String,
    pub remote_path: String,
    pub local_path: String,
    pub notes: String,
    pub save_secrets: bool,
    pub options: ConnectionOptions,
    pub max_transfers: Option<usize>,
    pub jump: Option<SiteJump>,
    pub proxy: Option<SiteProxy>,
    pub bookmarks: Bookmarks,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SiteList {
    pub folders: Vec<String>,
    pub sites: Vec<Site>,
    pub retired: Vec<RetiredSite>,
}

// A site of a protocol Hoplix no longer offers. It is hidden but written back unchanged, so
// downgrading brings it back and its saved passwords are not removed as orphans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetiredSite {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub protocol: String,
    pairs: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KnownSites {
    ids: HashSet<String>,
    folders: HashSet<String>,
}

// Sites

impl Site {
    pub fn new(name: &str) -> Self {
        Self {
            id: new_id(),
            name: name.to_string(),
            port: Protocol::default().default_port(),
            ..Self::default()
        }
    }

    pub fn display_path(&self) -> String {
        display_path(&self.folder, &self.name)
    }

    pub fn address(&self) -> String {
        let port = if self.port == self.protocol.default_port() {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        let path = if self.remote_path.starts_with('/') {
            self.remote_path.clone()
        } else if self.remote_path.is_empty() {
            String::new()
        } else {
            format!("/~/{}", self.remote_path)
        };
        format!("{}://{}{port}{path}", self.protocol.scheme(), self.host)
    }

    pub fn uses_key_file(&self) -> bool {
        self.protocol.supports_key_files() && self.auth == SiteAuth::KeyFile
    }

    pub fn uses_agent(&self) -> bool {
        self.protocol.supports_key_files() && self.auth == SiteAuth::Agent
    }

    pub fn effective_auth(&self) -> SiteAuth {
        self.auth.effective(self.protocol)
    }

    pub fn is_anonymous(&self) -> bool {
        self.effective_auth() == SiteAuth::Anonymous
    }

    pub fn active_jump(&self) -> Option<&SiteJump> {
        self.jump
            .as_ref()
            .filter(|_| self.protocol.supports_key_files())
    }

    pub fn to_params(&self, secret: Option<String>) -> ConnectionParams {
        ConnectionParams {
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            username: if self.is_anonymous() {
                ANONYMOUS_USER.to_string()
            } else {
                self.username.clone()
            },
            authentication: self.effective_auth().authentication(&self.key_path, secret),
        }
    }

    pub fn route(&self, jump_secret: Option<String>, proxy_secret: Option<String>) -> Route {
        let mut route = Route {
            proxy: self
                .proxy
                .as_ref()
                .map(|proxy| proxy.to_proxy(proxy_secret)),
            ..Route::default()
        };
        match self.active_jump() {
            Some(jump) if jump.relay => route.relay = Some(jump.to_relay(jump_secret)),
            Some(jump) => route.jump_hosts.push(jump.to_jump_host(jump_secret)),
            None => {}
        }
        route
    }

    pub fn saved_secret_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        if self.save_secrets && !self.is_anonymous() {
            names.push(secret_name(&self.id));
        }
        if self
            .jump
            .as_ref()
            .is_some_and(|jump| jump.save_secret && jump.uses_secret())
        {
            names.push(jump_secret_name(&self.id, 0));
        }
        if self
            .proxy
            .as_ref()
            .is_some_and(|proxy| proxy.save_secret && proxy.uses_secret())
        {
            names.push(proxy_secret_name(&self.id));
        }
        names
    }

    // Serialization

    fn from_section(section: &Section) -> Option<Self> {
        let id = section.get("id").filter(|id| is_valid_id(id))?.to_string();
        let protocol = section
            .get("protocol")
            .and_then(Protocol::from_saved_scheme)
            .unwrap_or_default();
        let text = |key: &str| section.get(key).unwrap_or_default().to_string();
        let seconds = |key: &str| options::seconds_from_text(section.get(key).unwrap_or_default());
        let defaults = ConnectionOptions::default();
        let options = ConnectionOptions {
            connect_timeout: seconds("connect_timeout").unwrap_or_default(),
            keepalive_interval: seconds("keepalive_interval").unwrap_or_default(),
            ftp_mode: section
                .get("ftp_mode")
                .and_then(FtpMode::from_key)
                .unwrap_or_default(),
            ftp_external_ip: section
                .get("ftp_external_ip")
                .and_then(|value| value.parse().ok())
                .unwrap_or(defaults.ftp_external_ip),
            ftp_encoding: section
                .get("ftp_encoding")
                .and_then(FileNameEncoding::from_key)
                .unwrap_or_default(),
            base_path: text("base_path"),
        };
        Some(Self {
            id,
            name: text("name"),
            folder: normalize_folder(&text("folder")),
            protocol,
            host: text("host"),
            port: section
                .get("port")
                .and_then(|port| port.parse().ok())
                .filter(|port| *port > 0)
                .unwrap_or(protocol.default_port()),
            username: text("username"),
            auth: SiteAuth::from_key(section.get("auth").unwrap_or_default()),
            key_path: text("key_path"),
            remote_path: text("remote_path"),
            local_path: text("local_path"),
            notes: text("notes"),
            save_secrets: section.get("save_secrets") == Some("true"),
            options,
            max_transfers: section
                .get("max_transfers")
                .and_then(|value| value.parse().ok())
                .filter(|count| (1..=MAX_SITE_TRANSFERS).contains(count)),
            jump: SiteJump::from_section(section),
            proxy: SiteProxy::from_section(section),
            bookmarks: Bookmarks::from_section(section),
        })
    }

    fn to_text(&self) -> String {
        let mut pairs = vec![
            ("id", self.id.clone()),
            ("name", self.name.clone()),
            ("folder", self.folder.clone()),
            ("protocol", self.protocol.scheme().to_string()),
            ("host", self.host.clone()),
            ("port", self.port.to_string()),
            ("username", self.username.clone()),
            ("auth", self.auth.key().to_string()),
            ("key_path", self.key_path.clone()),
            ("remote_path", self.remote_path.clone()),
            ("local_path", self.local_path.clone()),
            ("notes", self.notes.clone()),
            ("save_secrets", self.save_secrets.to_string()),
            (
                "connect_timeout",
                options::seconds_text(self.options.connect_timeout),
            ),
            (
                "keepalive_interval",
                options::seconds_text(self.options.keepalive_interval),
            ),
            ("ftp_mode", self.options.ftp_mode.key().to_string()),
            ("ftp_external_ip", self.options.ftp_external_ip.to_string()),
            ("ftp_encoding", self.options.ftp_encoding.key().to_string()),
            (
                "max_transfers",
                self.max_transfers
                    .map(|count| count.to_string())
                    .unwrap_or_default(),
            ),
        ];
        if !self.options.base_path.is_empty() {
            pairs.push(("base_path", self.options.base_path.clone()));
        }
        if let Some(jump) = &self.jump {
            pairs.extend(jump.pairs());
        }
        if let Some(proxy) = &self.proxy {
            pairs.extend(proxy.pairs());
        }
        pairs.extend(self.bookmarks.pairs());
        format!(
            "
[{SITE_SECTION}]
{}",
            key_value::write(&pairs)
        )
    }
}

// Retired sites

impl RetiredSite {
    fn from_section(section: &Section) -> Option<Self> {
        let protocol = section
            .get("protocol")
            .filter(|scheme| RETIRED_PROTOCOLS.contains(scheme))?;
        Some(Self {
            id: section.get("id").filter(|id| is_valid_id(id))?.to_string(),
            name: section.get("name").unwrap_or_default().to_string(),
            folder: normalize_folder(section.get("folder").unwrap_or_default()),
            protocol: protocol.to_string(),
            pairs: section.pairs.clone(),
        })
    }

    pub fn display_path(&self) -> String {
        display_path(&self.folder, &self.name)
    }

    fn to_text(&self) -> String {
        let pairs: Vec<(&str, String)> = self
            .pairs
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();
        format!("\n[{SITE_SECTION}]\n{}", key_value::write(&pairs))
    }
}

// Site lists

impl SiteList {
    pub fn parse(text: &str) -> Self {
        let mut list = Self::default();
        for section in key_value::parse_sections(text) {
            if section.name.is_empty() {
                list.folders.extend(
                    section
                        .pairs
                        .iter()
                        .filter(|(key, _)| key == "folder")
                        .map(|(_, value)| normalize_folder(value))
                        .filter(|folder| !folder.is_empty()),
                );
            } else if section.name == SITE_SECTION {
                if let Some(retired) = RetiredSite::from_section(&section) {
                    if !list.contains_id(&retired.id) {
                        list.retired.push(retired);
                    }
                } else if let Some(site) = Site::from_section(&section)
                    && !list.contains_id(&site.id)
                {
                    list.sites.push(site);
                }
            }
        }
        list.folders.sort();
        list.folders.dedup();
        list
    }

    pub fn to_text(&self) -> String {
        let mut text = String::from("# Hoplix sites\n");
        let folders: Vec<(&str, String)> = self
            .folders
            .iter()
            .map(|folder| ("folder", folder.clone()))
            .collect();
        text.push_str(&key_value::write(&folders));
        for site in &self.sites {
            text.push_str(&site.to_text());
        }
        for retired in &self.retired {
            text.push_str(&retired.to_text());
        }
        text
    }

    fn contains_id(&self, id: &str) -> bool {
        self.get(id).is_some() || self.is_retired(id)
    }

    pub fn is_retired(&self, id: &str) -> bool {
        self.retired.iter().any(|retired| retired.id == id)
    }

    // Storage

    pub fn load(directory: &Path) -> io::Result<Self> {
        Ok(read_if_present(&directory.join(SITES_FILE))?
            .map_or_else(Self::default, |text| Self::parse(&text)))
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        write_atomically(&directory.join(SITES_FILE), self.to_text().as_bytes())
    }

    // Merging

    pub fn known(&self) -> KnownSites {
        KnownSites {
            ids: self.sites.iter().map(|site| site.id.clone()).collect(),
            folders: self.folders.iter().cloned().collect(),
        }
    }

    pub fn adopt_added(&mut self, stored: Self, known: &mut KnownSites) -> usize {
        for folder in stored.folders {
            if !known.folders.contains(&folder) && !self.folders.contains(&folder) {
                self.folders.push(folder.clone());
            }
            known.folders.insert(folder);
        }
        self.folders.sort();
        for retired in stored.retired {
            if !self.contains_id(&retired.id) {
                self.retired.push(retired);
            }
        }
        let before = self.sites.len();
        for site in stored.sites {
            if known.ids.insert(site.id.clone()) && self.get(&site.id).is_none() {
                self.sites.push(site);
            }
        }
        self.sites.len() - before
    }

    // Folders

    pub fn all_folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self
            .folders
            .iter()
            .chain(self.sites.iter().map(|site| &site.folder))
            .filter(|folder| !folder.is_empty())
            .flat_map(|folder| {
                let parts: Vec<&str> = folder.split('/').collect();
                (1..=parts.len())
                    .map(|count| parts[..count].join("/"))
                    .collect::<Vec<_>>()
            })
            .collect();
        folders.sort_by(|a, b| {
            a.split('/')
                .zip(b.split('/'))
                .map(|(x, y)| crate::compare_names(x, y))
                .find(|ordering| ordering.is_ne())
                .unwrap_or_else(|| a.split('/').count().cmp(&b.split('/').count()))
        });
        folders.dedup();
        folders
    }

    pub fn add_folder(&mut self, folder: &str) -> Option<String> {
        let folder = normalize_folder(folder);
        if folder.is_empty() {
            return None;
        }
        if !self.folders.contains(&folder) {
            self.folders.push(folder.clone());
            self.folders.sort();
        }
        Some(folder)
    }

    pub fn remove_folder(&mut self, folder: &str) -> Vec<Site> {
        let inside =
            |candidate: &str| candidate == folder || candidate.starts_with(&format!("{folder}/"));
        self.folders.retain(|candidate| !inside(candidate));
        let (removed, kept) = std::mem::take(&mut self.sites)
            .into_iter()
            .partition(|site| inside(&site.folder));
        self.sites = kept;
        removed
    }

    // Sites

    pub fn get(&self, id: &str) -> Option<&Site> {
        self.sites.iter().find(|site| site.id == id)
    }

    pub fn upsert(&mut self, mut site: Site) {
        site.folder = normalize_folder(&site.folder);
        match self
            .sites
            .iter_mut()
            .find(|existing| existing.id == site.id)
        {
            Some(existing) => *existing = site,
            None => self.sites.push(site),
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<Site> {
        let index = self.sites.iter().position(|site| site.id == id)?;
        Some(self.sites.remove(index))
    }

    pub fn duplicate(&mut self, id: &str, name: &str) -> Option<Site> {
        let mut copy = self.get(id)?.clone();
        copy.id = new_id();
        copy.name = name.to_string();
        copy.save_secrets = false;
        if let Some(jump) = &mut copy.jump {
            jump.save_secret = false;
        }
        if let Some(proxy) = &mut copy.proxy {
            proxy.save_secret = false;
        }
        self.sites.push(copy.clone());
        Some(copy)
    }

    pub fn find(&self, reference: &str) -> Result<&Site, Vec<&Site>> {
        let reference = reference.trim();
        if let Some(site) = self.get(reference) {
            return Ok(site);
        }
        let matches: Vec<&Site> = self
            .sites
            .iter()
            .filter(|site| {
                site.name.eq_ignore_ascii_case(reference)
                    || site.display_path().eq_ignore_ascii_case(reference)
            })
            .collect();
        match matches.as_slice() {
            [site] => Ok(site),
            _ => Err(matches),
        }
    }

    pub fn find_retired(&self, reference: &str) -> Option<&RetiredSite> {
        let reference = reference.trim();
        self.retired.iter().find(|retired| {
            retired.id == reference
                || retired.name.eq_ignore_ascii_case(reference)
                || retired.display_path().eq_ignore_ascii_case(reference)
        })
    }

    pub fn sorted(&self) -> Vec<&Site> {
        let mut sites: Vec<&Site> = self.sites.iter().collect();
        sites.sort_by(|a, b| {
            crate::compare_names(&a.folder, &b.folder)
                .then_with(|| crate::compare_names(&a.name, &b.name))
        });
        sites
    }
}

// Helpers

fn display_path(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

pub fn normalize_folder(folder: &str) -> String {
    folder
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn new_id() -> String {
    let mut bytes = [0u8; ID_BYTES];
    if SystemRandom::new().fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        bytes.copy_from_slice(&nanos.to_le_bytes()[..ID_BYTES]);
    }
    key_value::to_hex(&bytes)
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_password;
    use crate::{Authentication, JumpHost, Proxy, ProxyKind};
    use std::path::PathBuf;

    fn site(name: &str, folder: &str) -> Site {
        Site {
            folder: folder.to_string(),
            host: "files.example.test".to_string(),
            username: "demo".to_string(),
            ..Site::new(name)
        }
    }

    // Serialization

    #[test]
    fn site_lists_round_trip_without_secrets() {
        let mut list = SiteList::default();
        list.add_folder(" Work / Empty ");
        let mut web = site("Web server", "Work/Clients");
        web.protocol = Protocol::FtpsExplicit;
        web.port = 2121;
        web.remote_path = "/var/www".to_string();
        web.local_path = "C:\\Sites".to_string();
        web.notes = "line one\nline two = with equals".to_string();
        web.save_secrets = true;
        web.bookmarks.add("Logs", "/var/log/app");
        web.bookmarks.add("Uploads", "/var/www/uploads");
        let mut backup = site("Backup", "");
        backup.auth = SiteAuth::KeyFile;
        backup.key_path = "C:\\keys\\id_ed25519".to_string();
        list.upsert(web.clone());
        list.upsert(backup.clone());

        let text = list.to_text();
        assert!(!text.contains("password ="));
        let parsed = SiteList::parse(&text);
        assert_eq!(parsed.folders, ["Work/Empty"]);
        assert_eq!(parsed.get(&web.id), Some(&web));
        assert_eq!(parsed.get(&backup.id), Some(&backup));
    }

    #[test]
    fn broken_entries_are_skipped_and_defaults_apply() {
        let parsed = SiteList::parse(
            "[site]\nname = no id\n[site]\nid = ok1\nprotocol = gopher\nport = 0\n[site]\nid = ok1\nname = duplicate\n[other]\nid = x\n",
        );
        assert_eq!(parsed.sites.len(), 1);
        let site = &parsed.sites[0];
        assert_eq!(site.protocol, Protocol::Sftp);
        assert_eq!(site.port, 22);
        assert!(!site.save_secrets);
    }

    #[test]
    fn scp_sites_connect_over_sftp_with_their_settings() {
        let parsed = SiteList::parse(
            "[site]
id = scp1
name = Build
protocol = scp
host = build.example.test
port = 2222
username = deploy
auth = key
key_path = id_demo
save_secrets = true
jump_host = hop.example.test
jump_username = demo
",
        );
        let site = &parsed.sites[0];
        assert_eq!(site.protocol, Protocol::Sftp);
        assert_eq!((site.port, site.username.as_str()), (2222, "deploy"));
        assert!(site.uses_key_file() && site.save_secrets && site.jump.is_some());
        assert!(site.to_text().contains("protocol = sftp"));
    }

    #[test]
    fn connection_options_round_trip() {
        let mut list = SiteList::default();
        let mut ftp = site("Legacy", "");
        ftp.protocol = Protocol::Ftp;
        ftp.options = ConnectionOptions {
            connect_timeout: Some(std::time::Duration::from_secs(45)),
            keepalive_interval: Some(std::time::Duration::from_secs(25)),
            ftp_mode: FtpMode::Active,
            ftp_external_ip: false,
            ftp_encoding: FileNameEncoding::Windows1252,
            base_path: String::new(),
        };
        ftp.max_transfers = Some(1);
        list.upsert(ftp.clone());
        let mut dav = site("Cloud", "");
        dav.protocol = Protocol::WebDavs;
        dav.options.base_path = "/remote.php/dav/files/demo/".to_string();
        list.upsert(dav.clone());
        let text = list.to_text();
        assert_eq!(text.matches("base_path").count(), 1);
        let parsed = SiteList::parse(&text);
        assert_eq!(parsed.get(&ftp.id), Some(&ftp));
        assert_eq!(parsed.get(&dav.id), Some(&dav));
        assert!(!list.to_text().contains("s3_bucket"));
    }

    #[test]
    fn s3_sites_are_hidden_but_kept_unchanged() {
        let text = "[site]
id = s3a
name = Media
folder = Work
protocol = s3
host = s3.example.test
username = demo-access
s3_bucket = demo-media
save_secrets = true
[site]
id = s3a
name = duplicate
protocol = sftp
[site]
id = keep1
name = Web
protocol = sftp
host = web.example.test
";
        let mut list = SiteList::parse(text);
        assert_eq!(list.sites.len(), 1);
        assert_eq!(list.retired.len(), 1);
        let retired = &list.retired[0];
        assert_eq!(
            (retired.name.as_str(), retired.protocol.as_str()),
            ("Media", "s3")
        );
        assert!(list.is_retired("s3a") && !list.is_retired("keep1"));
        assert!(list.find("Media").is_err());
        for reference in ["s3a", "media", " Media ", "Work/Media", "work/MEDIA"] {
            assert_eq!(list.find_retired(reference), Some(retired), "{reference}");
        }
        for reference in ["Work", "Other/Media", "keep1", "Web"] {
            assert_eq!(list.find_retired(reference), None, "{reference}");
        }

        list.remove("keep1");
        let saved = list.to_text();
        assert!(saved.contains("protocol = s3") && saved.contains("s3_bucket = demo-media"));
        assert_eq!(SiteList::parse(&saved).retired, list.retired);

        let mut open = SiteList::default();
        let mut known = open.known();
        open.adopt_added(SiteList::parse(text), &mut known);
        assert_eq!(open.retired, list.retired);
    }

    #[test]
    fn old_files_get_the_default_options() {
        let parsed = SiteList::parse(
            "# Hoplix sites
[site]
id = old1
name = Old
protocol = ftp
host = h
",
        );
        let site = &parsed.sites[0];
        assert_eq!(site.options, ConnectionOptions::default());
        assert!(site.options.ftp_external_ip);
        assert_eq!(site.max_transfers, None);
        let broken = SiteList::parse(
            "[site]
id = b1
connect_timeout = soon
keepalive_interval = 99999
ftp_mode = sideways
ftp_external_ip = maybe
ftp_encoding = ebcdic
max_transfers = 0
",
        );
        assert_eq!(broken.sites[0].options, ConnectionOptions::default());
        assert_eq!(broken.sites[0].max_transfers, None);
    }

    #[test]
    fn jump_hosts_and_proxies_round_trip_without_secrets() {
        let mut list = SiteList::default();
        let mut inner = site("Inner", "");
        inner.auth = SiteAuth::Agent;
        inner.save_secrets = false;
        inner.jump = Some(SiteJump {
            host: "bastion.test".to_string(),
            port: 2222,
            username: "hop".to_string(),
            auth: SiteAuth::KeyFile,
            key_path: "C:\\keys\\hop".to_string(),
            save_secret: true,
            relay: false,
        });
        inner.proxy = Some(SiteProxy {
            kind: ProxyKind::Http,
            host: "proxy.test".to_string(),
            port: 3128,
            username: "me".to_string(),
            save_secret: true,
        });
        list.upsert(inner.clone());
        let text = list.to_text();
        assert!(text.contains("auth = agent"));
        assert!(text.contains("jump_host = bastion.test"));
        assert!(text.contains("proxy = http"));
        let parsed = SiteList::parse(&text);
        assert_eq!(parsed.get(&inner.id), Some(&inner));
        assert_eq!(
            inner.saved_secret_names(),
            [jump_secret_name(&inner.id, 0), proxy_secret_name(&inner.id)]
        );

        let jump_passphrase = test_password();
        let route = inner.route(Some(jump_passphrase.clone()), Some(test_password()));
        assert_eq!(
            route.jump_hosts,
            [JumpHost {
                host: "bastion.test".to_string(),
                port: 2222,
                username: "hop".to_string(),
                authentication: Authentication::KeyFile {
                    path: PathBuf::from("C:\\keys\\hop"),
                    passphrase: Some(jump_passphrase),
                },
            }]
        );
        assert_eq!(
            route.proxy.as_ref().map(Proxy::label),
            Some("http://proxy.test:3128".to_string())
        );
        assert_eq!(inner.to_params(None).authentication, Authentication::Agent);

        inner.protocol = Protocol::Ftp;
        let route = inner.route(None, None);
        assert!(route.jump_hosts.is_empty());
        assert!(route.proxy.is_some());
        assert!(matches!(
            inner.to_params(None).authentication,
            Authentication::Password(_)
        ));

        list.upsert(inner.clone());
        let copy = list.duplicate(&inner.id, "Copy").expect("copied");
        assert!(copy.saved_secret_names().is_empty());
    }

    #[test]
    fn relays_round_trip_and_become_the_relay_of_the_route() {
        let mut list = SiteList::default();
        let mut inner = site("Relayed", "");
        inner.jump = Some(SiteJump {
            host: "relay.test".to_string(),
            port: 22,
            username: "gate".to_string(),
            auth: SiteAuth::Password,
            key_path: String::new(),
            save_secret: true,
            relay: true,
        });
        list.upsert(inner.clone());
        let text = list.to_text();
        assert!(text.contains("jump_relay = true"));
        assert_eq!(SiteList::parse(&text).get(&inner.id), Some(&inner));
        assert!(
            inner
                .saved_secret_names()
                .contains(&jump_secret_name(&inner.id, 0))
        );

        let secret = test_password();
        let route = inner.route(Some(secret.clone()), None);
        assert!(route.jump_hosts.is_empty());
        let relay = route.relay.expect("no relay");
        assert_eq!(relay.label(), "gate@relay.test");
        assert_eq!(relay.authentication, Authentication::Password(secret));

        inner.protocol = Protocol::Ftp;
        assert!(inner.route(None, None).is_direct());

        let copy = list.duplicate(&inner.id, "Copy").expect("copied");
        assert!(copy.jump.as_ref().is_some_and(|jump| jump.relay));
        assert!(copy.saved_secret_names().is_empty());
    }

    #[test]
    fn old_files_have_no_route() {
        let parsed = SiteList::parse("[site]\nid = old2\nhost = h\nauth = key\n");
        let site = &parsed.sites[0];
        assert_eq!(site.jump, None);
        assert_eq!(site.proxy, None);
        assert_eq!(site.auth, SiteAuth::KeyFile);
        assert!(site.route(None, None).is_direct());
    }

    // Folders

    #[test]
    fn folders_include_parents_and_sort_naturally() {
        let mut list = SiteList::default();
        list.upsert(site("a", "Work/Clients 10"));
        list.upsert(site("b", "Work/Clients 9"));
        list.add_folder("Home");
        assert_eq!(
            list.all_folders(),
            ["Home", "Work", "Work/Clients 9", "Work/Clients 10"]
        );
        assert_eq!(list.add_folder(" / "), None);
    }

    #[test]
    fn removing_a_folder_removes_its_sites() {
        let mut list = SiteList::default();
        list.add_folder("Work/Old");
        list.upsert(site("inside", "Work/Old"));
        list.upsert(site("deeper", "Work/Old/Archive"));
        list.upsert(site("sibling", "Work/Older"));
        let removed = list.remove_folder("Work/Old");
        assert_eq!(removed.len(), 2);
        assert_eq!(list.sites.len(), 1);
        assert!(list.folders.is_empty());
    }

    // Lookup

    #[test]
    fn sites_are_found_by_id_name_or_path() {
        let mut list = SiteList::default();
        let web = site("Web", "Work");
        list.upsert(web.clone());
        list.upsert(site("Web", "Home"));
        list.upsert(site("Mail", ""));
        assert_eq!(list.find(&web.id).map(|s| s.id.clone()), Ok(web.id.clone()));
        assert_eq!(
            list.find("work/web").map(|s| s.id.clone()),
            Ok(web.id.clone())
        );
        assert!(list.find("mail").is_ok());
        assert_eq!(list.find("Web").map(|_| ()).unwrap_err().len(), 2);
        assert!(list.find("nothing").unwrap_err().is_empty());
    }

    #[test]
    fn duplicates_get_new_ids_and_no_saved_secrets() {
        let mut list = SiteList::default();
        let mut original = site("Web", "");
        original.save_secrets = true;
        list.upsert(original.clone());
        let copy = list
            .duplicate(&original.id, "Web (copy)")
            .expect("site exists");
        assert_ne!(copy.id, original.id);
        assert!(!copy.save_secrets);
        assert_eq!(copy.host, original.host);
        assert_eq!(list.sites.len(), 2);
        assert_eq!(
            list.remove(&copy.id).map(|s| s.name),
            Some("Web (copy)".to_string())
        );
    }

    // Connections

    #[test]
    fn sites_build_params_and_addresses() {
        let mut web = site("Web", "");
        web.remote_path = "www".to_string();
        assert_eq!(web.address(), "sftp://files.example.test/~/www");
        let password = test_password();
        assert_eq!(
            web.to_params(Some(password.clone())).authentication,
            Authentication::Password(password)
        );
        web.auth = SiteAuth::KeyFile;
        web.key_path = "id".to_string();
        web.port = 2222;
        web.remote_path = "/srv".to_string();
        assert_eq!(web.address(), "sftp://files.example.test:2222/srv");
        assert_eq!(
            web.to_params(Some(String::new())).authentication,
            Authentication::KeyFile {
                path: PathBuf::from("id"),
                passphrase: None
            }
        );
        web.protocol = Protocol::Ftp;
        assert!(!web.uses_key_file());
    }

    #[test]
    fn anonymous_sites_need_no_secret() {
        let mut ftp = site("Public", "");
        ftp.protocol = Protocol::Ftp;
        ftp.auth = SiteAuth::Anonymous;
        ftp.save_secrets = true;
        assert!(ftp.is_anonymous());
        assert!(ftp.saved_secret_names().is_empty());
        let params = ftp.to_params(Some(test_password()));
        assert_eq!(params.username, crate::ANONYMOUS_USER);
        assert_eq!(params.authentication, Authentication::anonymous());
        let mut list = SiteList::default();
        list.upsert(ftp.clone());
        let text = list.to_text();
        assert!(text.contains("auth = anonymous"));
        assert_eq!(
            SiteList::parse(&text).get(&ftp.id).map(|site| site.auth),
            Some(SiteAuth::Anonymous)
        );
        ftp.protocol = Protocol::Sftp;
        assert!(!ftp.is_anonymous());
        assert_eq!(ftp.saved_secret_names().len(), 1);
    }

    #[test]
    fn ids_are_random_hex() {
        let (a, b) = (new_id(), new_id());
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert!(is_valid_id(&a));
        assert!(!is_valid_id("a b"));
    }

    // Merging

    #[test]
    fn sites_added_elsewhere_are_adopted_and_removed_ones_stay_removed() {
        let mut list = SiteList::default();
        list.add_folder("Old");
        let kept = site("Kept", "");
        let removed = site("Removed", "");
        list.upsert(kept.clone());
        list.upsert(removed.clone());
        let mut known = list.known();

        let mut stored = list.clone();
        let added = site("Imported", "New");
        stored.upsert(added.clone());
        stored.add_folder("New");
        let mut edited = kept.clone();
        edited.host = "elsewhere.example.test".to_string();
        stored.upsert(edited);

        list.remove(&removed.id);
        list.remove_folder("Old");
        let local = site("Local", "");
        list.upsert(local.clone());

        assert_eq!(list.adopt_added(stored.clone(), &mut known), 1);
        assert_eq!(list.folders, ["New"]);
        assert_eq!(list.get(&kept.id), Some(&kept));
        assert_eq!(list.get(&added.id), Some(&added));
        assert_eq!(list.get(&local.id), Some(&local));
        assert!(list.get(&removed.id).is_none());
        list.remove(&added.id);
        assert_eq!(list.adopt_added(stored, &mut known), 0);
        assert!(list.get(&added.id).is_none());
    }
}
