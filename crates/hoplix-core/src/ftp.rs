use std::borrow::Cow;
use std::fmt;
use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustls::ClientConfig;
use suppaftp::list::{File, ListParser};
use suppaftp::tokio::{
    AsyncRustlsConnector, AsyncRustlsFtpStream, AsyncRustlsStream, TransferStream,
};
use suppaftp::types::{FileType, Response};
use suppaftp::{Encoding, FtpError, FtpResult, Mode, Status};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::Sleep;
use tokio_rustls::TlsConnector;

use crate::connection::{Authentication, ConnectionParams, HostKeyTrust, Protocol};
use crate::file_system::{Reader, Writer, differs_only_in_case};
use crate::options::{ConnectionOptions, DEFAULT_CONNECT_TIMEOUT, FileNameEncoding, FtpMode};
use crate::posix_path;
use crate::proxy::Proxy;
use crate::{
    BoxFuture, Entry, EntryKind, Error, ErrorKind, FileSystem, HashAlgorithm, Properties, Result,
    certificates, date_time, decode_windows_1252, encode_windows_1252, mode_text, parse_mode,
    parse_permission_text,
};

// Constants

const KEEPALIVE_AFTER: Duration = Duration::from_secs(60);
const MAX_IDLE_CONNECTIONS: usize = 2;
const MAX_LISTING: usize = 64 * 1024 * 1024;
const LISTING_CHUNK: usize = 64 * 1024;
// Servers reply to a finished upload only once the file is written, and to a checksum only once
// they have read the whole file.
const SLOW_REPLY_TIMEOUT: Duration = Duration::from_secs(600);
const MLSD: &str = "MLSD";
const LIST: &str = "LIST";
const LIST_ALL: &str = "LIST -a";

// Types

type Client = AsyncRustlsFtpStream;
type Transfer = TransferStream<AsyncRustlsStream>;
type Finishing =
    Pin<Box<dyn Future<Output = (Box<Client>, std::result::Result<(), FtpError>)> + Send>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Capabilities {
    mlsd: bool,
    mlst: bool,
    rest_stream: bool,
    epsv: bool,
    utf8: bool,
    mfmt: bool,
    hashes: HashCommands,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct HashCommands {
    hash: [bool; 4],
    legacy: [bool; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HashCommand {
    Hash,
    Legacy(&'static str),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ListAll {
    #[default]
    Untested,
    Supported,
    Unsupported,
}

struct Session {
    params: ConnectionParams,
    options: ConnectionOptions,
    tls: Option<Arc<ClientConfig>>,
    rejection: Arc<StdMutex<Option<Error>>>,
    proxy: Option<Proxy>,
}

struct Control {
    client: Client,
    last_used: Instant,
    broken: bool,
    pending: bool,
    timeout: Duration,
    encoding: FileNameEncoding,
}

pub struct FtpFileSystem {
    session: Session,
    capabilities: Capabilities,
    control: Arc<Mutex<Control>>,
    idle: Arc<StdMutex<Vec<Client>>>,
    list_all: StdMutex<ListAll>,
    resumes_uploads: AtomicBool,
    label: String,
}

#[derive(Debug, Clone, Copy)]
struct Windows1252;

enum TransferState {
    Open {
        client: Box<Client>,
        stream: Transfer,
    },
    Finishing(Finishing),
    Done,
}

struct FtpTransfer {
    state: TransferState,
    idle: Arc<StdMutex<Vec<Client>>>,
    path: String,
    skip: u64,
    stall: Stall,
}

struct Stall {
    limit: Duration,
    timer: Pin<Box<Sleep>>,
    waiting: bool,
}

#[derive(Debug)]
struct ListingTooLarge;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct UnixDetails {
    name: String,
    permissions: Option<u32>,
    owner: Option<String>,
    group: Option<String>,
}

// Connecting

impl FtpFileSystem {
    pub async fn connect(
        params: &ConnectionParams,
        certificates: &Path,
        trust: Option<HostKeyTrust>,
    ) -> Result<Self> {
        Self::connect_via(params, None, certificates, trust).await
    }

    pub async fn connect_via(
        params: &ConnectionParams,
        proxy: Option<&Proxy>,
        certificates: &Path,
        trust: Option<HostKeyTrust>,
    ) -> Result<Self> {
        Self::connect_via_with(
            params,
            proxy,
            &ConnectionOptions::default(),
            certificates,
            trust,
        )
        .await
    }

    pub async fn connect_via_with(
        params: &ConnectionParams,
        proxy: Option<&Proxy>,
        options: &ConnectionOptions,
        certificates: &Path,
        trust: Option<HostKeyTrust>,
    ) -> Result<Self> {
        ensure_passive_mode(proxy, options.ftp_mode == FtpMode::Active)?;
        let rejection = Arc::new(StdMutex::new(None));
        let tls = if params.protocol.uses_tls() {
            Some(certificates::client_config(
                &params.host,
                params.port,
                certificates,
                trust,
                Arc::clone(&rejection),
            )?)
        } else {
            None
        };
        let session = Session {
            params: params.clone(),
            options: options.clone(),
            tls,
            rejection,
            proxy: proxy.cloned(),
        };
        let (client, capabilities) = session.open().await?;
        let control = Arc::new(Mutex::new(Control {
            client,
            last_used: Instant::now(),
            broken: false,
            pending: false,
            timeout: session.timeout(),
            encoding: options.ftp_encoding,
        }));
        if let Some(interval) = options.keepalive() {
            keep_alive(Arc::downgrade(&control), interval, session.timeout());
        }
        Ok(Self {
            session,
            capabilities,
            control,
            idle: Arc::new(StdMutex::new(Vec::new())),
            list_all: StdMutex::new(ListAll::Untested),
            resumes_uploads: AtomicBool::new(true),
            label: params.label(),
        })
    }

    async fn control(&self) -> Result<MutexGuard<'_, Control>> {
        let mut control = self.control.lock().await;
        let alive = !control.broken
            && !control.pending
            && (control.last_used.elapsed() < KEEPALIVE_AFTER
                || control.responds(self.session.timeout()).await);
        if !alive {
            control.broken = true;
            control.client = self.session.open().await?.0;
            control.broken = false;
            control.pending = false;
        }
        control.last_used = Instant::now();
        Ok(control)
    }

    async fn transfer_client(&self) -> Result<Client> {
        loop {
            let pooled = self.idle.lock().ok().and_then(|mut idle| idle.pop());
            let Some(mut client) = pooled else {
                return Ok(self.session.open().await?.0);
            };
            if responds(&mut client, self.session.timeout()).await {
                return Ok(client);
            }
        }
    }
}

impl Session {
    fn timeout(&self) -> Duration {
        self.options.timeout_or(DEFAULT_CONNECT_TIMEOUT)
    }

    async fn open(&self) -> Result<(Client, Capabilities)> {
        tokio::time::timeout(self.timeout(), self.establish())
            .await
            .map_err(|_| Error::new(ErrorKind::ConnectionFailed, self.params.host.clone()))?
    }

    async fn establish(&self) -> Result<(Client, Capabilities)> {
        let params = &self.params;
        let password = match &params.authentication {
            Authentication::Password(password) => password.clone(),
            Authentication::KeyFile { path, .. } => {
                return Err(Error::new(
                    ErrorKind::InvalidKey,
                    format!("{}: FTP does not support key files", path.display()),
                ));
            }
            Authentication::Agent => {
                return Err(Error::new(
                    ErrorKind::AuthenticationFailed,
                    format!("{}: FTP does not support SSH agents", params.label()),
                ));
            }
        };
        if let Some(proxy) = &self.proxy {
            return self
                .finish(self.connect_proxied(proxy).await?, &password)
                .await;
        }
        let address = (params.host.as_str(), params.port);
        let connected = match (params.protocol, &self.tls) {
            (Protocol::FtpsImplicit, Some(config)) => {
                match Client::connect_secure_implicit(address, connector(config), &params.host)
                    .await
                {
                    Ok(mut client) => protect_data(&mut client).await.map(|()| client),
                    Err(error) => Err(error),
                }
            }
            (Protocol::FtpsExplicit, Some(config)) => match Client::connect(address).await {
                Ok(client) => client.into_secure(connector(config), &params.host).await,
                Err(error) => Err(error),
            },
            _ => Client::connect(address).await,
        };
        let client = connected.map_err(|error| self.connect_error(&error))?;
        self.finish(client, &password).await
    }

    async fn connect_proxied(&self, proxy: &Proxy) -> Result<Client> {
        let params = &self.params;
        let stream = proxy.connect(&params.host, params.port).await?;
        let connected = match (params.protocol, &self.tls) {
            (Protocol::FtpsImplicit, Some(config)) => {
                match Client::connect_secure_implicit_with_stream(
                    stream,
                    connector(config),
                    &params.host,
                )
                .await
                {
                    Ok(mut client) => protect_data(&mut client).await.map(|()| client),
                    Err(error) => Err(error),
                }
            }
            (Protocol::FtpsExplicit, Some(config)) => {
                match Client::connect_with_stream(stream).await {
                    Ok(client) => client.into_secure(connector(config), &params.host).await,
                    Err(error) => Err(error),
                }
            }
            _ => Client::connect_with_stream(stream).await,
        };
        let client = connected.map_err(|error| self.connect_error(&error))?;
        let proxy = proxy.clone();
        let host = params.host.clone();
        Ok(client.passive_stream_builder(move |address| {
            let proxy = proxy.clone();
            let host = host.clone();
            Box::pin(async move {
                proxy
                    .connect(&host, address.port())
                    .await
                    .map_err(|error| FtpError::ConnectionError(io::Error::other(error.to_string())))
            })
        }))
    }

    async fn finish(&self, mut client: Client, password: &str) -> Result<(Client, Capabilities)> {
        let params = &self.params;
        let encoding = self.options.ftp_encoding;
        if encoding == FileNameEncoding::Windows1252 {
            client.set_encoding(Windows1252).await;
        }
        match client.login(params.username.as_str(), password).await {
            Ok(()) => {}
            Err(FtpError::UnexpectedResponse(response))
                if response.status == Status::NotLoggedIn =>
            {
                return Err(Error::new(ErrorKind::AuthenticationFailed, params.label()));
            }
            Err(error) => return Err(self.connect_error(&error)),
        }
        let features: Vec<(String, Option<String>)> = client
            .feat()
            .await
            .map(|features| features.into_iter().collect())
            .unwrap_or_default();
        let capabilities = capabilities(
            features
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_deref())),
        );
        if capabilities.utf8 && encoding == FileNameEncoding::Utf8 {
            let _ = client.opts("UTF8", Some("ON")).await;
        }
        client
            .transfer_type(FileType::Binary)
            .await
            .map_err(|error| ftp_error(&error, &params.host))?;
        let client = match data_mode(&self.options, capabilities) {
            Mode::Active => client.active_mode(self.timeout()),
            mode => {
                client.set_mode(mode);
                client.set_passive_nat_workaround(self.options.ftp_external_ip);
                client
            }
        };
        Ok((client, capabilities))
    }

    fn connect_error(&self, error: &FtpError) -> Error {
        let rejected = self.rejection.lock().ok().and_then(|mut slot| slot.take());
        rejected.unwrap_or_else(|| {
            Error::new(
                ErrorKind::ConnectionFailed,
                format!("{}: {error}", self.params.host),
            )
        })
    }
}

fn data_mode(options: &ConnectionOptions, capabilities: Capabilities) -> Mode {
    match options.ftp_mode {
        FtpMode::Active => Mode::Active,
        FtpMode::Passive if capabilities.epsv && options.ftp_external_ip => Mode::ExtendedPassive,
        FtpMode::Passive => Mode::Passive,
    }
}

// Keepalive

async fn responds(client: &mut Client, limit: Duration) -> bool {
    matches!(tokio::time::timeout(limit, client.noop()).await, Ok(Ok(())))
}

fn keep_alive(control: Weak<Mutex<Control>>, interval: Duration, limit: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Some(control) = control.upgrade() else {
                break;
            };
            let Ok(mut control) = control.try_lock() else {
                continue;
            };
            if control.broken || control.last_used.elapsed() < interval {
                continue;
            }
            if control.responds(limit).await {
                control.last_used = Instant::now();
            } else {
                control.broken = true;
            }
        }
    });
}

async fn protect_data(client: &mut Client) -> std::result::Result<(), FtpError> {
    client
        .custom_command("PBSZ 0", &[Status::CommandOk])
        .await?;
    client
        .custom_command("PROT P", &[Status::CommandOk])
        .await?;
    Ok(())
}

pub fn ensure_passive_mode(proxy: Option<&Proxy>, active: bool) -> Result<()> {
    match proxy {
        Some(proxy) if active => Err(Error::new(
            ErrorKind::ConnectionFailed,
            format!(
                "active FTP mode does not work through the proxy {}, use passive mode",
                proxy.label()
            ),
        )),
        _ => Ok(()),
    }
}

fn connector(config: &Arc<ClientConfig>) -> AsyncRustlsConnector {
    AsyncRustlsConnector::from(TlsConnector::from(Arc::clone(config)))
}

fn capabilities<'a>(features: impl Iterator<Item = (&'a str, Option<&'a str>)>) -> Capabilities {
    let mut capabilities = Capabilities::default();
    for (feature, value) in features {
        match feature.to_ascii_uppercase().as_str() {
            "MLSD" | "MLST" => {
                capabilities.mlsd = true;
                capabilities.mlst = true;
            }
            "REST" => capabilities.rest_stream = true,
            "EPSV" => capabilities.epsv = true,
            "UTF8" => capabilities.utf8 = true,
            "MFMT" => capabilities.mfmt = true,
            "HASH" => {
                for name in value.unwrap_or_default().split(';') {
                    if let Some(algorithm) = HashAlgorithm::from_name(name.trim_end_matches('*')) {
                        capabilities.hashes.hash[hash_index(algorithm)] = true;
                    }
                }
            }
            verb => {
                if let Some(algorithm) = legacy_algorithm(verb) {
                    capabilities.hashes.legacy[hash_index(algorithm)] = true;
                }
            }
        }
    }
    capabilities
}

// Checksums

const LEGACY_HASHES: [(&str, HashAlgorithm); 5] = [
    ("XSHA256", HashAlgorithm::Sha256),
    ("XSHA1", HashAlgorithm::Sha1),
    ("XSHA", HashAlgorithm::Sha1),
    ("XMD5", HashAlgorithm::Md5),
    ("XCRC", HashAlgorithm::Crc32),
];

fn hash_index(algorithm: HashAlgorithm) -> usize {
    HashAlgorithm::PREFERENCE
        .iter()
        .position(|candidate| *candidate == algorithm)
        .unwrap_or(0)
}

fn legacy_algorithm(verb: &str) -> Option<HashAlgorithm> {
    LEGACY_HASHES
        .iter()
        .find(|(name, _)| *name == verb)
        .map(|(_, algorithm)| *algorithm)
}

impl HashCommands {
    fn algorithms(self) -> Vec<HashAlgorithm> {
        HashAlgorithm::PREFERENCE
            .into_iter()
            .filter(|algorithm| self.command(*algorithm).is_some())
            .collect()
    }

    fn command(self, algorithm: HashAlgorithm) -> Option<HashCommand> {
        let index = hash_index(algorithm);
        if self.hash[index] {
            return Some(HashCommand::Hash);
        }
        if !self.legacy[index] {
            return None;
        }
        LEGACY_HASHES
            .iter()
            .find(|(_, candidate)| *candidate == algorithm)
            .map(|(verb, _)| HashCommand::Legacy(verb))
    }
}

fn parse_hash_reply(reply: &str, algorithm: HashAlgorithm) -> Option<Vec<u8>> {
    let line = reply.lines().find(|line| line.starts_with('2'))?;
    line.split_whitespace()
        .skip(1)
        .find_map(|token| crate::checksum::parse_hex_digest(token, algorithm))
}

impl FtpFileSystem {
    async fn remote_checksum(&self, path: &str, algorithm: HashAlgorithm) -> Result<Vec<u8>> {
        let command = self
            .capabilities
            .hashes
            .command(algorithm)
            .ok_or_else(|| crate::checksum::unsupported(path))?;
        let mut control = self.control().await?;
        let line = match command {
            HashCommand::Hash => {
                let selected = control
                    .call(async |client| client.opts("HASH", Some(algorithm.name())).await)
                    .await;
                control.check(selected, path)?;
                format!("HASH {path}")
            }
            HashCommand::Legacy(verb) => format!("{verb} {path}"),
        };
        let limit = SLOW_REPLY_TIMEOUT.max(control.timeout);
        let reply = match control
            .call_within(limit, async |client| {
                client
                    .custom_command(line, &[Status::File, Status::RequestedFileActionOk])
                    .await
            })
            .await
        {
            Ok(response) => response,
            Err(FtpError::UnexpectedResponse(response)) if response.body.starts_with(b"2") => {
                response
            }
            Err(error) => return Err(control.check::<()>(Err(error), path).unwrap_err()),
        };
        let text = String::from_utf8_lossy(&reply.body);
        parse_hash_reply(&text, algorithm)
            .ok_or_else(|| Error::new(ErrorKind::Other, format!("{path}: {}", text.trim())))
    }
}

// Renaming

impl FtpFileSystem {
    // A server that ignores case finds `A.txt` when only `a.txt` exists; only a listing shows
    // whether an entry with exactly the new name is there.
    async fn is_spelling_of_source(&self, from: &str, to: &str) -> bool {
        if !differs_only_in_case(from, to) {
            return false;
        }
        let name = posix_path::file_name(to);
        let folder = posix_path::parent(to).unwrap_or_else(|| ".".to_string());
        self.list(&folder)
            .await
            .is_ok_and(|entries| !entries.iter().any(|entry| entry.name == name))
    }
}

// Folders

impl FtpFileSystem {
    async fn make_directory(&self, path: &str) -> Result<()> {
        let mut control = self.control().await?;
        let result = control.call(async |client| client.mkdir(path).await).await;
        control.check(result, path)
    }
}

// Folder listings

impl FtpFileSystem {
    async fn list_lines(
        &self,
        control: &mut Control,
        path: &str,
        machine_readable: bool,
    ) -> Result<Vec<String>> {
        if machine_readable {
            let result = control.listing(MLSD).await;
            return control.check(result, path);
        }
        let command = match self.list_all() {
            ListAll::Untested => return self.test_list_all(control, path).await,
            ListAll::Supported => LIST_ALL,
            ListAll::Unsupported => LIST,
        };
        let result = control.listing(command).await;
        control.check(result, path)
    }

    // Servers that list with `ls`, such as vsftpd, leave out names that start with a dot unless
    // asked with `-a`. Servers that take `-a` for a name refuse it or list nothing; for them the
    // plain listing follows and stays in use.
    async fn test_list_all(&self, control: &mut Control, path: &str) -> Result<Vec<String>> {
        let result = control.listing(LIST_ALL).await;
        let refused = match result {
            Ok(lines) if lists_entries(&lines) => {
                self.set_list_all(ListAll::Supported);
                return Ok(lines);
            }
            Ok(_) => false,
            Err(FtpError::UnexpectedResponse(response)) if refuses_argument(response.status) => {
                true
            }
            Err(error) => return control.check(Err(error), path),
        };
        let result = control.listing(LIST).await;
        let lines = control.check(result, path)?;
        if refused || lists_entries(&lines) {
            self.set_list_all(ListAll::Unsupported);
        }
        Ok(lines)
    }

    fn list_all(&self) -> ListAll {
        self.list_all
            .lock()
            .map_or(ListAll::Untested, |list_all| *list_all)
    }

    fn set_list_all(&self, value: ListAll) {
        if let Ok(mut list_all) = self.list_all.lock() {
            *list_all = value;
        }
    }
}

// Resuming

// Returns the download and how many of its bytes to skip: a server that refuses to resume sends
// the whole file, which costs as much as starting over.
async fn retrieve(
    client: &mut Client,
    path: &str,
    offset: u64,
    limit: Duration,
) -> Result<(Transfer, u64)> {
    if offset > 0 {
        let start = usize::try_from(offset)
            .map_err(|_| Error::new(ErrorKind::Other, format!("{path}: offset")))?;
        let _ = client.resume_transfer(start).await;
        match within(limit, client.retr_as_stream(path)).await {
            Err(FtpError::UnexpectedResponse(response)) if is_refusal(&response) => {}
            result => {
                return result
                    .map(|stream| (stream, 0))
                    .map_err(|error| ftp_error(&error, path));
            }
        }
    }
    let stream = within(limit, client.retr_as_stream(path))
        .await
        .map_err(|error| ftp_error(&error, path))?;
    Ok((stream, offset))
}

impl FtpFileSystem {
    async fn store(&self, client: &mut Client, path: &str, offset: u64) -> Result<Transfer> {
        let limit = self.session.timeout();
        let result = if offset == 0 {
            within(limit, client.put_with_stream(path)).await
        } else if self.capabilities.rest_stream {
            let start = usize::try_from(offset)
                .map_err(|_| Error::new(ErrorKind::Other, format!("{path}: offset")))?;
            let _ = client.resume_transfer(start).await;
            within(limit, client.put_with_stream(path)).await
        } else {
            within(limit, client.append_with_stream(path)).await
        };
        match result {
            // Only the rest of the file is at hand here, so the next attempt has to start over.
            Err(FtpError::UnexpectedResponse(response))
                if offset > 0 && refuses_resume(&response) =>
            {
                self.resumes_uploads.store(false, Ordering::Relaxed);
                Err(Error::new(
                    ErrorKind::Unsupported,
                    format!(
                        "{path}: the server does not resume uploads, the next attempt uploads the whole file ({})",
                        response.as_string().unwrap_or_default().trim()
                    ),
                ))
            }
            result => result.map_err(|error| ftp_error(&error, path)),
        }
    }
}

// Interface

impl FileSystem for FtpFileSystem {
    fn label(&self) -> Option<String> {
        Some(self.label.clone())
    }

    fn url(&self, path: &str) -> Option<String> {
        Some(self.session.params.url(path))
    }

    fn home(&self) -> BoxFuture<'_, Result<String>> {
        Box::pin(async {
            let mut control = self.control().await?;
            let result = control.call(async |client| client.pwd().await).await;
            control.check(result, "/")
        })
    }

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut control = self.control().await?;
            let changed = control.call(async |client| client.cwd(&path).await).await;
            if let Err(error) = changed {
                let error = control.check::<()>(Err(error), &path).unwrap_err();
                return Err(control.refine_missing(error, &path).await);
            }
            let lines = self
                .list_lines(&mut control, &path, self.capabilities.mlsd)
                .await?;
            let mut entries: Vec<Entry> = lines
                .iter()
                .filter_map(|line| parse_line(line, self.capabilities.mlsd))
                .collect();
            for entry in entries.iter_mut().filter(|entry| entry.is_link) {
                let target = posix_path::join(&path, &entry.name);
                if control
                    .call(async |client| client.cwd(&target).await)
                    .await
                    .is_ok()
                {
                    entry.kind = EntryKind::Directory;
                    entry.size = None;
                }
            }
            Ok(entries)
        })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
        let path = path.to_string();
        Box::pin(async move {
            let name = self.file_name(&path).to_string();
            let mut control = self.control().await?;
            if self.capabilities.mlst {
                let result = control
                    .call(async |client| client.mlst(Some(&path)).await)
                    .await;
                let line = control.check(result, &path)?;
                let mut entry = ListParser::parse_mlst(&with_link_type(&line))
                    .map(|file| entry_from(name, &file))
                    .map_err(|error| Error::new(ErrorKind::Other, format!("{path}: {error}")))?;
                if entry.is_link
                    && control
                        .call(async |client| client.cwd(&path).await)
                        .await
                        .is_ok()
                {
                    entry.kind = EntryKind::Directory;
                    entry.size = None;
                }
                return Ok(entry);
            }
            if control
                .call(async |client| client.cwd(&path).await)
                .await
                .is_ok()
            {
                return Ok(directory_entry(name));
            }
            let result = control.call(async |client| client.size(&path).await).await;
            let size = control.check(result, &path)?;
            Ok(Entry {
                name,
                kind: EntryKind::File,
                size: Some(size as u64),
                modified: None,
                is_link: false,
                permissions: None,
                owner: None,
            })
        })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move {
            if self.metadata(&path).await.is_ok() {
                return Err(Error::new(ErrorKind::AlreadyExists, path));
            }
            self.make_directory(&path).await
        })
    }

    fn ensure_directory(&self, path: &str) -> BoxFuture<'_, Result<bool>> {
        let path = path.to_string();
        Box::pin(async move {
            match self.metadata(&path).await {
                Ok(entry) if entry.is_directory() => return Ok(false),
                Ok(_) => return Err(Error::new(ErrorKind::AlreadyExists, path)),
                Err(_) => {}
            }
            let Err(error) = self.make_directory(&path).await else {
                return Ok(true);
            };
            match self.metadata(&path).await {
                Ok(entry) if entry.is_directory() => Ok(false),
                _ => Err(error),
            }
        })
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut control = self.control().await?;
            let result = control.call(async |client| client.rm(&path).await).await;
            control.check(result, &path)
        })
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move {
            let result = {
                let mut control = self.control().await?;
                let result = control.call(async |client| client.rmdir(&path).await).await;
                control.check(result, &path)
            };
            match result {
                Err(error)
                    if error.kind() != ErrorKind::ConnectionFailed
                        && self
                            .list(&path)
                            .await
                            .is_ok_and(|entries| !entries.is_empty()) =>
                {
                    Err(Error::new(ErrorKind::DirectoryNotEmpty, path))
                }
                other => other,
            }
        })
    }

    fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, Result<()>> {
        let (from, to) = (from.to_string(), to.to_string());
        Box::pin(async move {
            if self.metadata(&to).await.is_ok() && !self.is_spelling_of_source(&from, &to).await {
                return Err(Error::new(ErrorKind::AlreadyExists, to));
            }
            let mut control = self.control().await?;
            let result = control
                .call(async |client| client.rename(&from, &to).await)
                .await;
            control.check(result, &from)
        })
    }

    fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Reader>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut client = self.transfer_client().await?;
            let limit = self.session.timeout();
            let (stream, skip) = retrieve(&mut client, &path, offset, limit).await?;
            let transfer = FtpTransfer::new(client, stream, Arc::clone(&self.idle), path, limit)
                .skipping(skip);
            Ok(Box::new(transfer) as Reader)
        })
    }

    fn open_write(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Writer>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut client = self.transfer_client().await?;
            let stream = self.store(&mut client, &path, offset).await?;
            let limit = self.session.timeout();
            let transfer = FtpTransfer::new(client, stream, Arc::clone(&self.idle), path, limit);
            Ok(Box::new(transfer) as Writer)
        })
    }

    fn can_append(&self) -> bool {
        self.resumes_uploads.load(Ordering::Relaxed)
    }

    fn can_set_modified(&self) -> bool {
        true
    }

    fn set_modified(&self, path: &str, modified: SystemTime) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move {
            let stamp = timestamp(modified)
                .ok_or_else(|| Error::new(ErrorKind::Other, format!("{path}: time")))?;
            let command = if self.capabilities.mfmt {
                "MFMT"
            } else {
                "MDTM"
            };
            let mut control = self.control().await?;
            let result = control
                .call(async |client| {
                    client
                        .custom_command(format!("{command} {stamp} {path}"), &[Status::File])
                        .await
                })
                .await;
            control.check(result, &path).map(|_| ())
        })
    }

    fn properties(&self, path: &str) -> BoxFuture<'_, Result<Properties>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut properties = Properties::from_entry(self.metadata(&path).await?);
            if properties.entry.modified.is_none() && !properties.entry.is_directory() {
                let mut control = self.control().await?;
                let result = control
                    .call(async |client| {
                        client
                            .custom_command(format!("MDTM {path}"), &[Status::File])
                            .await
                    })
                    .await;
                if let Ok(reply) = control.check(result, &path) {
                    properties.entry.modified =
                        parse_mdtm_reply(&String::from_utf8_lossy(&reply.body));
                }
            }
            let mut details = UnixDetails::default();
            if self.capabilities.mlst {
                let mut control = self.control().await?;
                let result = control
                    .call(async |client| client.mlst(Some(&path)).await)
                    .await;
                if let Ok(line) = control.check(result, &path) {
                    details = machine_details(&line);
                }
            }
            if details.permissions.is_none()
                && let Some(parent) = self.parent(&path)
            {
                let name = self.file_name(&path).to_string();
                let mut control = self.control().await?;
                if control
                    .call(async |client| client.cwd(&parent).await)
                    .await
                    .is_ok()
                {
                    let result = self.list_lines(&mut control, &parent, false).await;
                    if let Some(found) = result.ok().and_then(|lines| {
                        lines
                            .iter()
                            .filter_map(|line| list_details(line))
                            .find(|found| found.name == name)
                    }) {
                        details = found;
                    }
                }
            }
            properties.permissions = details.permissions;
            properties.owner = details.owner;
            properties.group = details.group;
            Ok(properties)
        })
    }

    fn can_set_permissions(&self) -> bool {
        true
    }

    fn set_permissions(&self, path: &str, mode: u32) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move {
            let mut control = self.control().await?;
            let result = control
                .call(async |client| {
                    client
                        .site(format!("CHMOD {} {path}", mode_text(mode)))
                        .await
                })
                .await;
            match result {
                Err(FtpError::UnexpectedResponse(response))
                    if matches!(response.status.code(), 500 | 502 | 504) =>
                {
                    Err(Error::new(
                        ErrorKind::Unsupported,
                        format!(
                            "{path}: {}",
                            response.as_string().unwrap_or_default().trim()
                        ),
                    ))
                }
                other => control.check(other, &path).map(|_| ()),
            }
        })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            let idle: Vec<Client> = self
                .idle
                .lock()
                .map(|mut idle| idle.drain(..).collect())
                .unwrap_or_default();
            let limit = self.session.timeout();
            for mut client in idle {
                let _ = within(limit, client.quit()).await;
            }
            let _ = within(limit, async {
                self.control.lock().await.client.quit().await
            })
            .await;
        })
    }

    fn checksum_algorithms(&self) -> BoxFuture<'_, Vec<HashAlgorithm>> {
        let algorithms = self.capabilities.hashes.algorithms();
        Box::pin(async move { algorithms })
    }

    fn checksum(&self, path: &str, algorithm: HashAlgorithm) -> BoxFuture<'_, Result<Vec<u8>>> {
        let path = path.to_string();
        Box::pin(async move { self.remote_checksum(&path, algorithm).await })
    }

    fn join(&self, base: &str, name: &str) -> String {
        posix_path::join(base, name)
    }

    fn parent(&self, path: &str) -> Option<String> {
        posix_path::parent(path)
    }

    fn file_name<'a>(&self, path: &'a str) -> &'a str {
        posix_path::file_name(path)
    }
}

impl Encoding for Windows1252 {
    fn decode(&self, bytes: &[u8]) -> String {
        decode_windows_1252(bytes)
    }

    fn encode(&self, text: &str) -> io::Result<Vec<u8>> {
        encode_windows_1252(text).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "not representable in Windows-1252",
            )
        })
    }
}

impl fmt::Debug for FtpFileSystem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FtpFileSystem")
            .field("label", &self.label)
            .field("capabilities", &self.capabilities)
            .finish_non_exhaustive()
    }
}

// Control connection

impl Control {
    // suppaftp reads a reply only after sending its command; a future dropped in between, for
    // example by a stopped search or a timeout, leaves the reply for the next command to read.
    async fn call<T>(
        &mut self,
        command: impl AsyncFnOnce(&mut Client) -> FtpResult<T>,
    ) -> FtpResult<T> {
        self.call_within(self.timeout, command).await
    }

    async fn call_within<T>(
        &mut self,
        limit: Duration,
        command: impl AsyncFnOnce(&mut Client) -> FtpResult<T>,
    ) -> FtpResult<T> {
        self.pending = true;
        let result = within(limit, command(&mut self.client)).await;
        self.pending = is_timeout(&result);
        result
    }

    async fn listing(&mut self, command: &str) -> FtpResult<Vec<String>> {
        let (limit, encoding) = (self.timeout, self.encoding);
        self.pending = true;
        let result = read_listing(&mut self.client, command, limit, encoding).await;
        self.pending = is_timeout(&result);
        result
    }

    async fn responds(&mut self, limit: Duration) -> bool {
        matches!(
            self.call_within(limit, async |client| client.noop().await)
                .await,
            Ok(())
        )
    }

    fn check<T>(&mut self, result: std::result::Result<T, FtpError>, path: &str) -> Result<T> {
        result.map_err(|error| {
            if matches!(error, FtpError::ConnectionError(_) | FtpError::BadResponse)
                && !is_unencodable(&error)
            {
                self.broken = true;
            }
            ftp_error(&error, path)
        })
    }

    async fn refine_missing(&mut self, error: Error, path: &str) -> Error {
        if error.kind() == ErrorKind::NotFound
            && self
                .call(async |client| client.size(path).await)
                .await
                .is_ok()
        {
            return Error::new(ErrorKind::NotADirectory, path);
        }
        error
    }
}

// Transfers

impl FtpTransfer {
    fn new(
        client: Client,
        stream: Transfer,
        idle: Arc<StdMutex<Vec<Client>>>,
        path: String,
        limit: Duration,
    ) -> Self {
        Self {
            state: TransferState::Open {
                client: Box::new(client),
                stream,
            },
            idle,
            path,
            skip: 0,
            stall: Stall::new(limit),
        }
    }

    fn skipping(mut self, bytes: u64) -> Self {
        self.skip = bytes;
        self
    }

    fn begin_finish(&mut self) {
        if !matches!(self.state, TransferState::Open { .. }) {
            return;
        }
        let limit = SLOW_REPLY_TIMEOUT.max(self.stall.limit);
        if let TransferState::Open { client, stream } =
            std::mem::replace(&mut self.state, TransferState::Done)
        {
            self.state = TransferState::Finishing(Box::pin(async move {
                let result = within(limit, stream.finish()).await;
                (client, result)
            }));
        }
    }

    fn poll_finish(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.begin_finish();
        let TransferState::Finishing(finishing) = &mut self.state else {
            return Poll::Ready(Ok(()));
        };
        let (client, result) = ready!(finishing.as_mut().poll(context));
        self.state = TransferState::Done;
        match result {
            Ok(()) => {
                if let Ok(mut idle) = self.idle.lock()
                    && idle.len() < MAX_IDLE_CONNECTIONS
                {
                    idle.push(*client);
                }
                Poll::Ready(Ok(()))
            }
            // Most servers send their verdict, such as a full disk, only after the data.
            Err(error) => Poll::Ready(Err(io::Error::other(ftp_error(&error, &self.path)))),
        }
    }
}

impl AsyncRead for FtpTransfer {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if let TransferState::Open { stream, .. } = &mut this.state {
            loop {
                let before = buffer.filled().len();
                let polled = Pin::new(&mut *stream).poll_read(context, buffer);
                ready!(this.stall.watch(polled, context, &this.path))?;
                let read = buffer.filled().len() - before;
                if read == 0 {
                    break;
                }
                if this.skip == 0 {
                    return Poll::Ready(Ok(()));
                }
                let skipped = usize::try_from(this.skip).map_or(read, |skip| skip.min(read));
                this.skip -= skipped as u64;
                buffer.filled_mut()[before..].copy_within(skipped.., 0);
                buffer.set_filled(before + read - skipped);
                if read > skipped {
                    return Poll::Ready(Ok(()));
                }
            }
        }
        if this.skip > 0 {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the file is shorter than the part already copied",
            )));
        }
        this.poll_finish(context)
    }
}

impl AsyncWrite for FtpTransfer {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match &mut this.state {
            TransferState::Open { stream, .. } => {
                let polled = Pin::new(stream).poll_write(context, data);
                this.stall.watch(polled, context, &this.path)
            }
            _ => Poll::Ready(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match &mut this.state {
            TransferState::Open { stream, .. } => {
                let polled = Pin::new(stream).poll_flush(context);
                this.stall.watch(polled, context, &this.path)
            }
            _ => Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let TransferState::Open { stream, .. } = &mut this.state {
            let polled = Pin::new(stream).poll_flush(context);
            ready!(this.stall.watch(polled, context, &this.path))?;
        }
        this.poll_finish(context)
    }
}

// Timeouts

async fn within<T>(limit: Duration, operation: impl Future<Output = FtpResult<T>>) -> FtpResult<T> {
    tokio::time::timeout(limit, operation)
        .await
        .unwrap_or_else(|_| {
            Err(FtpError::ConnectionError(io::Error::from(
                io::ErrorKind::TimedOut,
            )))
        })
}

fn is_timeout<T>(result: &FtpResult<T>) -> bool {
    matches!(result, Err(FtpError::ConnectionError(error)) if error.kind() == io::ErrorKind::TimedOut)
}

// Only the time spent waiting for the server counts, so a slow but steady transfer goes on.
impl Stall {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            timer: Box::pin(tokio::time::sleep(limit)),
            waiting: false,
        }
    }

    fn watch<T>(
        &mut self,
        polled: Poll<io::Result<T>>,
        context: &mut Context<'_>,
        path: &str,
    ) -> Poll<io::Result<T>> {
        if polled.is_ready() {
            self.waiting = false;
            return polled;
        }
        if !self.waiting {
            self.waiting = true;
            self.timer
                .as_mut()
                .reset(tokio::time::Instant::now() + self.limit);
        }
        match self.timer.as_mut().poll(context) {
            Poll::Ready(()) => Poll::Ready(Err(io::Error::other(Error::new(
                ErrorKind::ConnectionFailed,
                format!("{path}: timed out"),
            )))),
            Poll::Pending => Poll::Pending,
        }
    }
}

// Listings

// Listings come over a data connection like files, so a server that stops sending, or never
// stops, is caught the same way.
async fn read_listing(
    client: &mut Client,
    command: &str,
    limit: Duration,
    encoding: FileNameEncoding,
) -> FtpResult<Vec<String>> {
    let opening = client.custom_data_command(command, &[Status::AboutToSend, Status::AlreadyOpen]);
    let (_, mut stream) = within(limit, opening).await?;
    let mut data = Vec::new();
    let mut chunk = vec![0; LISTING_CHUNK];
    loop {
        let read = within(limit, async {
            stream
                .read(&mut chunk)
                .await
                .map_err(FtpError::ConnectionError)
        })
        .await?;
        if read == 0 {
            break;
        }
        if data.len() + read > MAX_LISTING {
            return Err(FtpError::ConnectionError(io::Error::new(
                io::ErrorKind::InvalidData,
                ListingTooLarge,
            )));
        }
        data.extend_from_slice(&chunk[..read]);
    }
    within(limit, stream.finish()).await?;
    Ok(listing_lines(&data, encoding))
}

fn listing_lines(data: &[u8], encoding: FileNameEncoding) -> Vec<String> {
    data.split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty())
        .map(|line| match encoding {
            FileNameEncoding::Utf8 => String::from_utf8_lossy(line).into_owned(),
            FileNameEncoding::Windows1252 => decode_windows_1252(line),
        })
        .collect()
}

fn lists_entries(lines: &[String]) -> bool {
    lines.iter().any(|line| {
        ListParser::parse_posix(line)
            .or_else(|_| ListParser::parse_dos(line))
            .is_ok()
    })
}

// 450 and 550 come from servers that look for a file named `-a`, 500 to 504 from servers that
// reject the argument.
fn refuses_argument(status: Status) -> bool {
    matches!(status.code(), 450 | 500..=504 | 550)
}

fn parse_line(line: &str, machine_readable: bool) -> Option<Entry> {
    let file = if machine_readable {
        let facts = line
            .split("; ")
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if facts.contains("type=cdir") || facts.contains("type=pdir") {
            return None;
        }
        ListParser::parse_mlsd(&with_link_type(line)).ok()?
    } else {
        ListParser::parse_posix(line)
            .or_else(|_| ListParser::parse_dos(line))
            .ok()?
    };
    let name = file.name().to_string();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let mut entry = entry_from(name, &file);
    let details = if machine_readable {
        Some(machine_details(line))
    } else {
        list_details(line)
    };
    if let Some(details) = details {
        entry.permissions = details.permissions;
        entry.owner = details.owner;
    }
    Some(entry)
}

// suppaftp knows only the types of RFC 3659, while ProFTPD reports symbolic links as
// `OS.unix=symlink` and Pure-FTPd as `OS.unix=slink:<target>`.
fn with_link_type(line: &str) -> Cow<'_, str> {
    let Some(end) = line.find("; ").filter(|_| !line.starts_with(' ')) else {
        return Cow::Borrowed(line);
    };
    let (facts, name) = line.split_at(end);
    if !facts.split(';').any(is_link_type) {
        return Cow::Borrowed(line);
    }
    let facts: Vec<&str> = facts
        .split(';')
        .map(|fact| {
            if is_link_type(fact) {
                "type=link"
            } else {
                fact
            }
        })
        .collect();
    Cow::Owned(format!("{}{name}", facts.join(";")))
}

fn is_link_type(fact: &str) -> bool {
    fact.split_once('=').is_some_and(|(key, value)| {
        let value = value.to_ascii_lowercase();
        key.eq_ignore_ascii_case("type")
            && (value == "os.unix=symlink" || value.starts_with("os.unix=slink"))
    })
}

fn machine_details(line: &str) -> UnixDetails {
    let line = line.strip_prefix(' ').unwrap_or(line);
    let (facts, name) = match line.find("; ") {
        Some(end) => (&line[..=end], &line[end + 2..]),
        None => ("", line.trim()),
    };
    let mut details = UnixDetails {
        name: name.to_string(),
        ..UnixDetails::default()
    };
    let (mut uid, mut gid) = (None, None);
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "unix.mode" => details.permissions = parse_mode(value),
            "unix.owner" | "unix.ownername" => details.owner = Some(value.to_string()),
            "unix.group" | "unix.groupname" => details.group = Some(value.to_string()),
            "unix.uid" => uid = Some(value.to_string()),
            "unix.gid" => gid = Some(value.to_string()),
            _ => {}
        }
    }
    details.owner = details.owner.or(uid);
    details.group = details.group.or(gid);
    details
}

fn list_details(line: &str) -> Option<UnixDetails> {
    let file = ListParser::parse_posix(line).ok()?;
    let fields: Vec<&str> = line.split_whitespace().collect();
    Some(UnixDetails {
        name: file.name().to_string(),
        permissions: fields
            .first()
            .and_then(|field| field.get(1..10))
            .and_then(parse_permission_text),
        owner: fields.get(2).map(ToString::to_string),
        group: fields.get(3).map(ToString::to_string),
    })
}

fn entry_from(name: String, file: &File) -> Entry {
    if file.is_directory() {
        let mut entry = directory_entry(name);
        entry.modified = Some(file.modified());
        return entry;
    }
    Entry {
        name,
        kind: EntryKind::File,
        size: (!file.is_symlink()).then_some(file.size() as u64),
        modified: Some(file.modified()),
        is_link: file.is_symlink(),
        permissions: None,
        owner: None,
    }
}

fn directory_entry(name: String) -> Entry {
    Entry {
        name,
        kind: EntryKind::Directory,
        size: None,
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

// Times

fn timestamp(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    date_time::format_utc(i64::try_from(seconds).ok()?, "%Y%m%d%H%M%S")
}

fn parse_mdtm_reply(reply: &str) -> Option<SystemTime> {
    let line = reply.lines().find(|line| line.starts_with("213"))?;
    let stamp = line.get(4..)?.trim();
    let digits = stamp.split('.').next()?;
    if digits.len() != 14 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part = |range: std::ops::Range<usize>| digits[range].parse::<i64>().ok();
    let seconds = date_time::seconds_from_utc(
        part(0..4)?,
        part(4..6)?,
        part(6..8)?,
        part(8..10)?,
        part(10..12)?,
        part(12..14)?,
    )?;
    date_time::system_time(seconds)
}

// Errors

// suppaftp knows only some reply codes, such as no 554 for a refused `REST` offset.
fn reply_code(response: &Response) -> u32 {
    response
        .body
        .get(..3)
        .and_then(|digits| std::str::from_utf8(digits).ok())
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| response.status.code())
}

fn is_refusal(response: &Response) -> bool {
    matches!(reply_code(response), 450..=459 | 500..=599)
}

// `REST` itself is refused with 500 to 504, an offset the transfer cannot use with 554, and
// servers that allow resuming downloads only, such as ProFTPD, say so in the text.
fn refuses_resume(response: &Response) -> bool {
    matches!(reply_code(response), 500..=504 | 554)
        || response
            .as_string()
            .is_ok_and(|text| text.to_ascii_lowercase().contains("restart"))
}

impl fmt::Display for ListingTooLarge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the folder listing is larger than {} MiB",
            MAX_LISTING / 1024 / 1024
        )
    }
}

impl std::error::Error for ListingTooLarge {}

fn is_listing_too_large(error: &FtpError) -> bool {
    matches!(error, FtpError::ConnectionError(source)
        if source.get_ref().is_some_and(|inner| inner.is::<ListingTooLarge>()))
}

fn is_unencodable(error: &FtpError) -> bool {
    matches!(error, FtpError::ConnectionError(source) if source.kind() == io::ErrorKind::InvalidInput)
}

fn ftp_error(error: &FtpError, path: &str) -> Error {
    if is_unencodable(error) {
        return Error::new(
            ErrorKind::Other,
            format!("{path}: the name cannot be written in the file name encoding of this site"),
        );
    }
    if is_listing_too_large(error) {
        return Error::new(ErrorKind::Other, format!("{path}: {ListingTooLarge}"));
    }
    match error {
        FtpError::ConnectionError(_) | FtpError::BadResponse => {
            Error::new(ErrorKind::ConnectionFailed, format!("{path}: {error}"))
        }
        FtpError::UnexpectedResponse(response) => {
            let text = response
                .as_string()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let kind = match response.status.code() {
                421 | 425 | 426 => ErrorKind::ConnectionFailed,
                530 => ErrorKind::PermissionDenied,
                550 if text.contains("permission") || text.contains("denied") => {
                    ErrorKind::PermissionDenied
                }
                550 if text.contains("exists") => ErrorKind::AlreadyExists,
                550 => ErrorKind::NotFound,
                553 => ErrorKind::PermissionDenied,
                452 | 552 => ErrorKind::InsufficientStorage,
                _ => ErrorKind::Other,
            };
            let reply = response.as_string().unwrap_or_default();
            let reply = reply.trim();
            match kind {
                ErrorKind::Other | ErrorKind::ConnectionFailed => {
                    Error::new(kind, format!("{path}: {reply}"))
                }
                // The general message covers both a full disk and a quota; the reply tells which.
                ErrorKind::InsufficientStorage if !reply.is_empty() => {
                    Error::new(kind, format!("{path} ({reply})"))
                }
                _ => Error::new(kind, path),
            }
        }
        _ => Error::new(ErrorKind::Other, format!("{path}: {error}")),
    }
}

#[cfg(test)]
mod tests;
