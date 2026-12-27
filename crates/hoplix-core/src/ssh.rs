use std::borrow::Cow;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::MethodKind;
use russh::client::{self, AuthResult, DisconnectReason, Handle, KeyboardInteractiveAuthResponse};
use russh::kex;
use russh::keys::{
    Algorithm, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::Instant;

use crate::connection::{
    Authentication, ConnectionParams, HostAddress, HostKeyApprover, HostKeyTrust,
};
use crate::keyboard_interactive::{
    self, AuthChannel, Methods, NextSignIn, Outcome, PromptField, PromptRequest, Prompter,
    SharedPrompter, SignIn, Step,
};
use crate::options::{DEFAULT_CONNECT_TIMEOUT, DEFAULT_SSH_KEEPALIVE};
use crate::route::Route;
use crate::{BoxFuture, ConnectionOptions, Error, ErrorKind, Result, proxy, ssh_agent};

// Constants

const INACTIVITY_TIMEOUT: Duration = Duration::from_secs(600);
// russh offers these groups only on request, but some hardened servers accept nothing else.
const FALLBACK_KEY_EXCHANGES: [kex::Name; 4] = [
    kex::DH_G18_SHA512,
    kex::DH_G17_SHA512,
    kex::DH_G16_SHA512,
    kex::DH_G15_SHA512,
];
const PROMPT_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);
const MIN_REMAINING: Duration = Duration::from_secs(5);
const MAX_FAREWELL: usize = 300;
pub const SERVER_CLOSED: &str = "the server closed the connection";

// Reconnecting

static AUTO_RECONNECT: AtomicBool = AtomicBool::new(true);

pub fn set_auto_reconnect(enabled: bool) {
    AUTO_RECONNECT.store(enabled, Ordering::Relaxed);
}

pub fn auto_reconnect() -> bool {
    AUTO_RECONNECT.load(Ordering::Relaxed)
}

pub(crate) trait SshSession: Send + Sync + Sized {
    fn link(&self) -> &SshLink;

    fn reestablish(target: &SshTarget) -> impl Future<Output = Result<Self>> + Send;
}

pub(crate) struct Reconnecting<S> {
    target: SshTarget,
    slot: AsyncMutex<Arc<S>>,
}

impl<S: SshSession> Reconnecting<S> {
    pub fn new(target: SshTarget, session: S) -> Self {
        Self {
            target,
            slot: AsyncMutex::new(Arc::new(session)),
        }
    }

    pub fn target(&self) -> &SshTarget {
        &self.target
    }

    pub async fn latest(&self) -> Arc<S> {
        Arc::clone(&*self.slot.lock().await)
    }

    pub async fn current(&self) -> Result<Arc<S>> {
        let mut slot = self.slot.lock().await;
        if slot.link().is_closed() {
            if !auto_reconnect() {
                return Err(self.target.closed_error());
            }
            *slot = Arc::new(S::reestablish(&self.target).await?);
        }
        Ok(Arc::clone(&slot))
    }

    async fn reconnect(&self, stale: &Arc<S>) -> Result<Arc<S>> {
        let mut slot = self.slot.lock().await;
        if Arc::ptr_eq(&slot, stale) {
            *slot = Arc::new(S::reestablish(&self.target).await?);
        }
        Ok(Arc::clone(&slot))
    }

    pub async fn run<T, F, Fut>(&self, operation: F) -> Result<T>
    where
        F: Fn(Arc<S>) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let session = self.current().await?;
        match operation(Arc::clone(&session)).await {
            Err(error) if error.kind() == ErrorKind::ConnectionFailed && auto_reconnect() => {
                let session = self.reconnect(&session).await?;
                operation(session).await
            }
            result => result,
        }
    }
}

// Types

pub(crate) struct SshTarget {
    pub params: ConnectionParams,
    route: Route,
    options: ConnectionOptions,
    known_hosts: PathBuf,
    accepted_keys: Vec<HostKeyTrust>,
    prompter: Option<SharedPrompter>,
}

pub(crate) struct SshLink {
    pub handle: Handle<HostKeyCheck>,
    jumps: Vec<Handle<HostKeyCheck>>,
}

pub(crate) struct HostKeyCheck {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    trusted: Vec<HostKeyTrust>,
    hop: Option<String>,
    approver: Option<HostKeyApprover>,
    rejection: Arc<Mutex<Option<Error>>>,
    accepted: Arc<Mutex<Option<String>>>,
    farewell: Slot<String>,
}

pub(crate) struct Hop<'a> {
    host: &'a str,
    port: u16,
    username: Cow<'a, str>,
    authentication: &'a Authentication,
    label: String,
    is_target: bool,
    next: Option<NextHop<'a>>,
}

struct NextHop<'a> {
    label: String,
    password: Option<&'a str>,
}

struct KeyTrust<'a> {
    known_hosts: &'a Path,
    trusted: Vec<HostKeyTrust>,
    approver: Option<HostKeyApprover>,
}

struct PausingPrompter {
    inner: SharedPrompter,
    deadline: Arc<Mutex<Instant>>,
}

struct HandleAuth<'a> {
    handle: &'a mut Handle<HostKeyCheck>,
    hop: &'a Hop<'a>,
}

type Slot<T> = Arc<Mutex<Option<T>>>;

// Host keys

pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

impl HostKeyCheck {
    fn check(&mut self, key: &PublicKey) -> std::result::Result<(), Error> {
        let approver = self.approver.take();
        let error = match self.verify(key) {
            Err(error) if error.kind() == ErrorKind::UnknownHostKey => error,
            result => return result,
        };
        let error = match &self.hop {
            Some(label) => error.at_hop(label.clone()),
            None => error,
        };
        let Some(trust) = approver
            .and_then(|approve| approve(&error))
            .filter(|trust| trust.answers(&error))
        else {
            return Err(error);
        };
        self.trusted.push(trust);
        self.verify(key)
    }

    fn verify(&self, key: &PublicKey) -> std::result::Result<(), Error> {
        let fingerprint = fingerprint(key);
        let known = known_keys(&self.host, self.port, &self.known_hosts)?;
        if known.iter().any(|known| known.key_data() == key.key_data()) {
            return Ok(());
        }
        // Like OpenSSH, any other key of a known server counts as changed, also one of another
        // type; otherwise offering only another type would pass as a first contact.
        if !known.is_empty() {
            return Err(Error::new(ErrorKind::HostKeyChanged, fingerprint)
                .at_address(&self.host, self.port));
        }
        match self
            .trusted
            .iter()
            .find(|trust| trust.applies_to(&self.host, self.port, &fingerprint))
        {
            Some(trust) => {
                if trust.remember {
                    russh::keys::known_hosts::learn_known_hosts_path(
                        &self.host,
                        self.port,
                        key,
                        &self.known_hosts,
                    )
                    .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))?;
                }
                Ok(())
            }
            None => Err(Error::new(ErrorKind::UnknownHostKey, fingerprint)
                .at_address(&self.host, self.port)),
        }
    }
}

fn known_keys(host: &str, port: u16, known_hosts: &Path) -> Result<Vec<PublicKey>> {
    russh::keys::known_hosts::known_host_keys_path(host, port, known_hosts)
        .map(|keys| keys.into_iter().map(|(_, key)| key).collect())
        .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))
}

// The key types known for a server go first, as in OpenSSH, so a server that also has a key of
// another type proves itself with the known one.
fn known_types_first(preferred: &[Algorithm], known: &[Algorithm]) -> Vec<Algorithm> {
    let is_known = |algorithm: &Algorithm| known.iter().any(|key| same_key_type(key, algorithm));
    let (first, rest): (Vec<Algorithm>, Vec<Algorithm>) =
        preferred.iter().cloned().partition(is_known);
    first.into_iter().chain(rest).collect()
}

// RSA keys are offered with several signature hashes, and each of them checks the same key.
fn same_key_type(key: &Algorithm, offered: &Algorithm) -> bool {
    key == offered
        || matches!(
            (key, offered),
            (Algorithm::Rsa { .. }, Algorithm::Rsa { .. })
        )
}

impl client::Handler for HostKeyCheck {
    type Error = russh::Error;

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> std::result::Result<(), Self::Error> {
        match reason {
            DisconnectReason::ReceivedDisconnect(info) => {
                if let (Some(message), Ok(mut slot)) =
                    (clean_farewell(&info.message), self.farewell.lock())
                {
                    *slot = Some(message);
                }
                Ok(())
            }
            DisconnectReason::Error(error) => Err(error),
        }
    }

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let key = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(certificate) => {
                PublicKey::from(certificate.public_key().clone())
            }
        };
        match self.check(&key) {
            Ok(()) => {
                if let Ok(mut accepted) = self.accepted.lock() {
                    *accepted = Some(fingerprint(&key));
                }
                Ok(true)
            }
            Err(error) => {
                if let Ok(mut rejection) = self.rejection.lock() {
                    *rejection = Some(error);
                }
                Ok(false)
            }
        }
    }
}

// Targets

impl SshTarget {
    pub async fn connect(
        params: &ConnectionParams,
        route: &Route,
        options: &ConnectionOptions,
        known_hosts: &Path,
        trusted: &[HostKeyTrust],
        prompter: Option<SharedPrompter>,
        approver: Option<HostKeyApprover>,
    ) -> Result<(Self, SshLink)> {
        let keys = KeyTrust {
            known_hosts,
            trusted: trusted.to_vec(),
            approver,
        };
        let (link, accepted_keys) =
            establish(params, route, options, keys, prompter.clone()).await?;
        let target = Self {
            params: params.clone(),
            route: route.clone(),
            options: options.clone(),
            known_hosts: known_hosts.to_path_buf(),
            accepted_keys,
            prompter,
        };
        Ok((target, link))
    }

    pub async fn reconnect(&self) -> Result<SshLink> {
        let keys = KeyTrust {
            known_hosts: &self.known_hosts,
            trusted: self.accepted_keys.clone(),
            approver: None,
        };
        establish(
            &self.params,
            &self.route,
            &self.options,
            keys,
            self.prompter.clone(),
        )
        .await
        .map(|(link, _)| link)
    }

    pub fn closed_error(&self) -> Error {
        Error::new(ErrorKind::ConnectionFailed, self.params.host.clone())
    }
}

impl SshLink {
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub async fn disconnect(&self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        for jump in self.jumps.iter().rev() {
            let _ = jump
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
    }
}

// Connecting

impl Prompter for PausingPrompter {
    fn answer(&self, request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>> {
        Box::pin(async move {
            let now = Instant::now();
            let remaining = self
                .deadline
                .lock()
                .map(|mut deadline| {
                    let remaining = deadline.saturating_duration_since(now);
                    *deadline = now + PROMPT_PAUSE;
                    remaining
                })
                .unwrap_or(MIN_REMAINING);
            let answer = self.inner.answer(request).await;
            if let Ok(mut deadline) = self.deadline.lock() {
                *deadline = Instant::now() + remaining.max(MIN_REMAINING);
            }
            answer
        })
    }
}

async fn establish(
    params: &ConnectionParams,
    route: &Route,
    options: &ConnectionOptions,
    keys: KeyTrust<'_>,
    prompter: Option<SharedPrompter>,
) -> Result<(SshLink, Vec<HostKeyTrust>)> {
    let deadline = Arc::new(Mutex::new(
        Instant::now() + options.timeout_or(DEFAULT_CONNECT_TIMEOUT),
    ));
    let prompter = prompter.map(|inner| {
        Arc::new(PausingPrompter {
            inner,
            deadline: Arc::clone(&deadline),
        }) as SharedPrompter
    });
    let waiting: Slot<Error> = Arc::new(Mutex::new(None));
    let mut work = std::pin::pin!(open_connection(
        params,
        route,
        options,
        keys,
        prompter.as_ref(),
        &waiting
    ));
    loop {
        let until = deadline
            .lock()
            .map(|deadline| *deadline)
            .unwrap_or_else(|_| Instant::now());
        tokio::select! {
            result = &mut work => return result,
            () = tokio::time::sleep_until(until) => {
                let expired = deadline.lock().map_or(true, |deadline| *deadline <= Instant::now());
                if expired {
                    let late = waiting.lock().ok().and_then(|mut slot| slot.take());
                    return Err(late.unwrap_or_else(|| Error::timed_out(&params.host, params.port)));
                }
            }
        }
    }
}

pub(crate) fn hops<'a>(params: &'a ConnectionParams, route: &'a Route) -> Vec<Hop<'a>> {
    let mut hops: Vec<Hop<'a>> = route
        .jump_hosts
        .iter()
        .map(|jump| Hop {
            host: &jump.host,
            port: jump.port,
            username: Cow::Borrowed(&jump.username),
            authentication: &jump.authentication,
            label: jump.label(),
            is_target: false,
            next: None,
        })
        .collect();
    hops.push(match &route.relay {
        Some(relay) => Hop {
            host: &relay.host,
            port: relay.port,
            username: Cow::Owned(relay.login(params)),
            authentication: &relay.authentication,
            label: relay.label(),
            is_target: true,
            next: Some(NextHop {
                label: params.label(),
                password: match &params.authentication {
                    Authentication::Password(password) => Some(password),
                    Authentication::KeyFile { .. } | Authentication::Agent => None,
                },
            }),
        },
        None => Hop {
            host: &params.host,
            port: params.port,
            username: Cow::Borrowed(&params.username),
            authentication: &params.authentication,
            label: params.label(),
            is_target: true,
            next: None,
        },
    });
    hops
}

async fn open_connection(
    params: &ConnectionParams,
    route: &Route,
    options: &ConnectionOptions,
    keys: KeyTrust<'_>,
    prompter: Option<&SharedPrompter>,
    waiting: &Slot<Error>,
) -> Result<(SshLink, Vec<HostKeyTrust>)> {
    let mut accepted_keys = Vec::new();
    let mut jumps: Vec<Handle<HostKeyCheck>> = Vec::new();
    let mut target = None;
    let mut farewells: Vec<Farewell> = Vec::new();
    for hop in hops(params, route) {
        let proxy = route.proxy.as_ref().filter(|_| jumps.is_empty());
        if let Ok(mut slot) = waiting.lock() {
            *slot = Some(at_hop(proxy::timed_out(proxy, hop.host, hop.port), &hop));
        }
        let config = hop_config(&hop, options, keys.known_hosts);
        let (check, rejection, accepted) =
            host_key_check(&hop, keys.known_hosts, &keys.trusted, keys.approver.clone());
        farewells.push(Farewell {
            label: hop.label.clone(),
            is_target: hop.is_target,
            message: Arc::clone(&check.farewell),
        });
        let connected = match jumps.last() {
            None => {
                let stream = proxy::open_tcp(route.proxy.as_ref(), hop.host, hop.port)
                    .await
                    .map_err(|error| at_hop(error, &hop))?;
                start_session(&config, stream, check, &hop, &rejection).await
            }
            Some(previous) => {
                let channel = previous
                    .channel_open_direct_tcpip(hop.host, u32::from(hop.port), "127.0.0.1", 0)
                    .await
                    .map_err(|error| at_hop(connection_error(hop.host, &error), &hop))
                    .map_err(|error| explain_closed(error, &farewells))?;
                start_session(&config, channel.into_stream(), check, &hop, &rejection).await
            }
        };
        let mut handle = connected.map_err(|error| explain_closed(error, &farewells))?;
        if let Some(fingerprint) = accepted.lock().ok().and_then(|mut slot| slot.take()) {
            accepted_keys.push(accepted_key(&hop, fingerprint));
        }
        authenticate(&mut handle, &hop, prompter)
            .await
            .map_err(|error| at_hop(error, &hop))
            .map_err(|error| explain_closed(error, &farewells))?;
        if hop.is_target {
            target = Some(handle);
        } else {
            jumps.push(handle);
        }
    }
    let Some(handle) = target else {
        return Err(Error::new(ErrorKind::ConnectionFailed, params.host.clone()));
    };
    Ok((SshLink { handle, jumps }, accepted_keys))
}

fn hop_config(
    hop: &Hop<'_>,
    options: &ConnectionOptions,
    known_hosts: &Path,
) -> Arc<client::Config> {
    let mut config = client::Config::default();
    config.inactivity_timeout = Some(INACTIVITY_TIMEOUT);
    config.keepalive_interval = Some(options.keepalive().unwrap_or(DEFAULT_SSH_KEEPALIVE));
    config.preferred.kex.to_mut().extend(FALLBACK_KEY_EXCHANGES);
    // An unreadable file is reported by the key check of this hop.
    let known: Vec<Algorithm> = known_keys(hop.host, hop.port, known_hosts)
        .unwrap_or_default()
        .iter()
        .map(PublicKey::algorithm)
        .collect();
    config.preferred.key = Cow::Owned(known_types_first(&config.preferred.key, &known));
    Arc::new(config)
}

pub(crate) fn accepted_key(hop: &Hop<'_>, fingerprint: String) -> HostKeyTrust {
    HostKeyTrust {
        address: HostAddress::new(hop.host, hop.port),
        fingerprint,
        remember: false,
    }
}

pub(crate) fn host_key_check(
    hop: &Hop<'_>,
    known_hosts: &Path,
    trusted: &[HostKeyTrust],
    approver: Option<HostKeyApprover>,
) -> (HostKeyCheck, Slot<Error>, Slot<String>) {
    let rejection = Arc::new(Mutex::new(None));
    let accepted = Arc::new(Mutex::new(None));
    let check = HostKeyCheck {
        host: hop.host.to_string(),
        port: hop.port,
        known_hosts: known_hosts.to_path_buf(),
        trusted: trusted.to_vec(),
        hop: (!hop.is_target || hop.next.is_some()).then(|| hop.label.clone()),
        approver,
        rejection: Arc::clone(&rejection),
        accepted: Arc::clone(&accepted),
        farewell: Arc::new(Mutex::new(None)),
    };
    (check, rejection, accepted)
}

async fn start_session<S>(
    config: &Arc<client::Config>,
    stream: S,
    check: HostKeyCheck,
    hop: &Hop<'_>,
    rejection: &Slot<Error>,
) -> Result<Handle<HostKeyCheck>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    client::connect_stream(Arc::clone(config), stream, check)
        .await
        .map_err(|error| {
            let rejected = rejection.lock().ok().and_then(|mut slot| slot.take());
            at_hop(
                rejected.unwrap_or_else(|| connection_error(hop.host, &error)),
                hop,
            )
        })
}

fn at_hop(error: Error, hop: &Hop<'_>) -> Error {
    if hop.is_target || error.hop().is_some() {
        error
    } else {
        error.at_hop(hop.label.clone())
    }
}

// Authentication

async fn authenticate(
    handle: &mut Handle<HostKeyCheck>,
    hop: &Hop<'_>,
    prompter: Option<&SharedPrompter>,
) -> Result<()> {
    let password = match hop.authentication {
        Authentication::Password(password) => Some(password.as_str()),
        Authentication::KeyFile { .. } | Authentication::Agent => None,
    };
    let context = SignIn {
        label: &hop.label,
        jump: !hop.is_target,
        password,
        prompter,
        next: hop.next.as_ref().map(|next| NextSignIn {
            label: &next.label,
            password: next.password,
        }),
    };
    let mut channel = HandleAuth { handle, hop };
    keyboard_interactive::sign_in(&mut channel, &context).await
}

// Decrypting a key runs bcrypt with many rounds, which must not block a runtime thread.
async fn load_key(path: PathBuf, passphrase: Option<String>) -> Result<PrivateKey> {
    let shown = path.display().to_string();
    tokio::task::spawn_blocking(move || {
        russh::keys::load_secret_key(&path, passphrase.as_deref())
            .map_err(|error| Error::new(ErrorKind::InvalidKey, format!("{shown}: {error}")))
    })
    .await
    .map_err(|error| Error::new(ErrorKind::Other, error.to_string()))?
}

fn methods(set: &russh::MethodSet) -> Methods {
    Methods {
        known: !set.is_empty(),
        password: set.contains(&MethodKind::Password),
        keyboard: set.contains(&MethodKind::KeyboardInteractive),
    }
}

fn outcome(result: &AuthResult) -> Outcome {
    match result {
        AuthResult::Success => Outcome::Success,
        AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => Outcome::Failure {
            methods: methods(remaining_methods),
            partial: *partial_success,
        },
    }
}

fn step(response: KeyboardInteractiveAuthResponse) -> Step {
    match response {
        KeyboardInteractiveAuthResponse::Success => Step::Done(Outcome::Success),
        KeyboardInteractiveAuthResponse::Failure {
            remaining_methods,
            partial_success,
        } => Step::Done(Outcome::Failure {
            methods: methods(&remaining_methods),
            partial: partial_success,
        }),
        KeyboardInteractiveAuthResponse::InfoRequest {
            name,
            instructions,
            prompts,
        } => Step::Ask {
            name,
            instruction: instructions,
            fields: prompts
                .into_iter()
                .map(|prompt| PromptField {
                    text: prompt.prompt,
                    echo: prompt.echo,
                })
                .collect(),
        },
    }
}

impl HandleAuth<'_> {
    fn user(&self) -> String {
        self.hop.username.to_string()
    }

    fn failed(&self, error: &russh::Error) -> Error {
        connection_error(self.hop.host, error)
    }

    async fn primary_outcome(&mut self) -> Result<Outcome> {
        let user = self.user();
        match self.hop.authentication {
            Authentication::KeyFile { path, passphrase } => {
                let key = load_key(path.clone(), passphrase.clone()).await?;
                let hash = self
                    .handle
                    .best_supported_rsa_hash()
                    .await
                    .ok()
                    .flatten()
                    .flatten();
                let result = self
                    .handle
                    .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                    .await
                    .map_err(|error| self.failed(&error))?;
                Ok(outcome(&result))
            }
            Authentication::Agent => {
                let result = ssh_agent::authenticate(self.handle, &user, &self.hop.label).await?;
                Ok(outcome(&result))
            }
            Authentication::Password(_) => Ok(Outcome::Failure {
                methods: Methods::default(),
                partial: false,
            }),
        }
    }
}

impl AuthChannel for HandleAuth<'_> {
    fn probe(&mut self) -> BoxFuture<'_, Result<Outcome>> {
        Box::pin(async move {
            let user = self.user();
            let result = self
                .handle
                .authenticate_none(user)
                .await
                .map_err(|error| self.failed(&error))?;
            Ok(outcome(&result))
        })
    }

    fn primary(&mut self) -> BoxFuture<'_, Result<Outcome>> {
        Box::pin(self.primary_outcome())
    }

    fn password(&mut self, password: String) -> BoxFuture<'_, Result<Outcome>> {
        Box::pin(async move {
            let user = self.user();
            let result = self
                .handle
                .authenticate_password(user, password)
                .await
                .map_err(|error| self.failed(&error))?;
            Ok(outcome(&result))
        })
    }

    fn keyboard_start(&mut self) -> BoxFuture<'_, Result<Step>> {
        Box::pin(async move {
            let user = self.user();
            let response = self
                .handle
                .authenticate_keyboard_interactive_start(user, None)
                .await
                .map_err(|error| self.failed(&error))?;
            Ok(step(response))
        })
    }

    fn keyboard_respond(&mut self, answers: Vec<String>) -> BoxFuture<'_, Result<Step>> {
        Box::pin(async move {
            let response = self
                .handle
                .authenticate_keyboard_interactive_respond(answers)
                .await
                .map_err(|error| self.failed(&error))?;
            Ok(step(response))
        })
    }
}

// Closed connections

struct Farewell {
    label: String,
    is_target: bool,
    message: Slot<String>,
}

fn clean_farewell(message: &str) -> Option<String> {
    let cleaned: String = message
        .chars()
        .map(|character| {
            if character.is_control() || keyboard_interactive::is_bidi_control(character) {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned: String = cleaned.chars().take(MAX_FAREWELL).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn explain_closed(error: Error, farewells: &[Farewell]) -> Error {
    if error.kind() != ErrorKind::ConnectionFailed {
        return error;
    }
    let said = farewells.iter().find_map(|farewell| {
        let message = farewell.message.lock().ok()?.clone()?;
        Some((farewell, message))
    });
    let Some((farewell, message)) = said else {
        return error;
    };
    let explained = Error::new(
        ErrorKind::ConnectionFailed,
        format!("{}: {SERVER_CLOSED}: {message}", farewell.label),
    );
    if farewell.is_target {
        explained
    } else {
        explained.at_hop(farewell.label.clone())
    }
}

pub(crate) fn connection_error(host: &str, error: &russh::Error) -> Error {
    Error::new(ErrorKind::ConnectionFailed, format!("{host}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{closed_port, silent_listener};
    use crate::{JumpHost, Protocol, Reason};

    const SHARED_KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    const JUMP: &str = "bastion.example.test";
    const TARGET: &str = "127.0.0.1";

    fn shared_key() -> PublicKey {
        PublicKey::from_openssh(SHARED_KEY).expect("invalid test key")
    }

    fn known_hosts(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("hoplix-ssh-hops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        directory.join("known_hosts")
    }

    fn routed() -> (ConnectionParams, Route) {
        let params = ConnectionParams {
            protocol: Protocol::Sftp,
            host: TARGET.to_string(),
            port: 22,
            username: "demo".to_string(),
            authentication: Authentication::Agent,
        };
        let route = Route {
            proxy: None,
            jump_hosts: vec![JumpHost {
                host: JUMP.to_string(),
                port: 22,
                username: "hop".to_string(),
                authentication: Authentication::Agent,
            }],
            relay: None,
        };
        (params, route)
    }

    fn verify_hops(known_hosts: &Path, trusted: &[HostKeyTrust]) -> Vec<Result<()>> {
        let (params, route) = routed();
        hops(&params, &route)
            .iter()
            .map(|hop| {
                host_key_check(hop, known_hosts, trusted, None)
                    .0
                    .verify(&shared_key())
            })
            .collect()
    }

    fn jump_trust(remember: bool) -> HostKeyTrust {
        HostKeyTrust {
            address: HostAddress::new(JUMP, 22),
            fingerprint: fingerprint(&shared_key()),
            remember,
        }
    }

    fn is_known(known_hosts: &Path, host: &str) -> bool {
        russh::keys::check_known_hosts_path(host, 22, &shared_key(), known_hosts)
            .is_ok_and(|known| known)
    }

    // Host keys

    #[test]
    fn a_trusted_jump_host_key_does_not_trust_the_target() {
        let known_hosts = known_hosts("once");
        let results = verify_hops(&known_hosts, &[jump_trust(false)]);
        assert_eq!(results[0], Ok(()));
        let error = results[1].clone().expect_err("the target was trusted");
        assert_eq!(error.kind(), ErrorKind::UnknownHostKey);
        assert_eq!(error.detail(), fingerprint(&shared_key()));
        assert_eq!(error.address(), Some(&HostAddress::new(TARGET, 22)));
        assert!(!known_hosts.exists());

        let target = HostKeyTrust::for_error(&error, false).expect("no trust");
        let results = verify_hops(&known_hosts, &[jump_trust(false), target]);
        assert!(results.iter().all(Result::is_ok), "{results:?}");
    }

    #[test]
    fn remembering_only_learns_the_confirmed_host() {
        let known_hosts = known_hosts("remember");
        let results = verify_hops(&known_hosts, &[jump_trust(true)]);
        assert_eq!(results[0], Ok(()));
        assert_eq!(
            results[1].as_ref().map_err(Error::kind),
            Err(ErrorKind::UnknownHostKey)
        );
        assert!(is_known(&known_hosts, JUMP));
        assert!(!is_known(&known_hosts, TARGET));
        let results = verify_hops(&known_hosts, &[]);
        assert_eq!(results[0], Ok(()));
        assert!(results[1].is_err());
        if let Some(directory) = known_hosts.parent() {
            std::fs::remove_dir_all(directory).expect("cleaning up failed");
        }
    }

    #[test]
    fn reconnecting_keeps_the_trust_of_each_hop() {
        let (params, route) = routed();
        let accepted: Vec<HostKeyTrust> = hops(&params, &route)
            .iter()
            .map(|hop| accepted_key(hop, fingerprint(&shared_key())))
            .collect();
        assert_eq!(
            accepted
                .iter()
                .map(|trust| (trust.address.host.as_str(), trust.remember))
                .collect::<Vec<_>>(),
            [(JUMP, false), (TARGET, false)]
        );
        let known_hosts = known_hosts("reconnect");
        let results = verify_hops(&known_hosts, &accepted);
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        let results = verify_hops(&known_hosts, &accepted[..1]);
        assert!(results[0].is_ok() && results[1].is_err());
        assert!(!known_hosts.exists());
    }

    // Approval

    const OTHER_KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAMFXGfub7DVPOlNqMOh39/orRG1ZSnX+Lia1VA2q19H";

    fn other_key() -> PublicKey {
        PublicKey::from_openssh(OTHER_KEY).expect("invalid test key")
    }

    fn approving(
        answer: impl Fn(&Error) -> Option<HostKeyTrust> + Send + Sync + 'static,
    ) -> (HostKeyApprover, Arc<Mutex<Vec<Error>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let approver: HostKeyApprover = Arc::new(move |error: &Error| {
            log.lock().expect("poisoned").push(error.clone());
            answer(error)
        });
        (approver, asked)
    }

    #[test]
    fn approvals_count_once_and_only_for_the_shown_key() {
        let known_hosts = known_hosts("approve");
        let (params, route) = routed();
        let hops = hops(&params, &route);
        let (approver, asked) = approving(|error| HostKeyTrust::for_error(error, false));
        for hop in &hops {
            let (mut check, ..) =
                host_key_check(hop, &known_hosts, &[], Some(Arc::clone(&approver)));
            assert_eq!(check.check(&shared_key()), Ok(()));
            assert_eq!(check.check(&shared_key()), Ok(()));
            let error = check
                .check(&other_key())
                .expect_err("another key was accepted");
            assert_eq!(error.kind(), ErrorKind::UnknownHostKey);
        }
        let asked = asked.lock().expect("poisoned");
        assert_eq!(
            asked
                .iter()
                .map(|error| (error.hop(), error.address().cloned()))
                .collect::<Vec<_>>(),
            [
                (
                    Some("hop@bastion.example.test"),
                    Some(HostAddress::new(JUMP, 22))
                ),
                (None, Some(HostAddress::new(TARGET, 22))),
            ]
        );
        assert!(!known_hosts.exists());
    }

    #[test]
    fn a_declined_key_is_not_asked_about_again() {
        let known_hosts = known_hosts("decline");
        let (params, route) = routed();
        let hops = hops(&params, &route);
        let (approver, asked) = approving(|_| None);
        let (mut check, ..) = host_key_check(&hops[1], &known_hosts, &[], Some(approver));
        for _ in 0..2 {
            let error = check.check(&shared_key()).expect_err("accepted");
            assert_eq!(error.kind(), ErrorKind::UnknownHostKey);
        }
        assert_eq!(asked.lock().expect("poisoned").len(), 1);
    }

    #[test]
    fn approvals_for_another_address_or_key_are_ignored() {
        let known_hosts = known_hosts("mismatch");
        let (params, route) = routed();
        let hops = hops(&params, &route);
        let wrong = [
            jump_trust(true),
            HostKeyTrust {
                address: HostAddress::new(TARGET, 22),
                fingerprint: fingerprint(&other_key()),
                remember: true,
            },
            HostKeyTrust {
                address: HostAddress::new(TARGET, 23),
                fingerprint: fingerprint(&shared_key()),
                remember: true,
            },
        ];
        for trust in wrong {
            let (approver, _) = approving(move |_| Some(trust.clone()));
            let (mut check, ..) = host_key_check(&hops[1], &known_hosts, &[], Some(approver));
            let error = check.check(&shared_key()).expect_err("accepted");
            assert_eq!(error.kind(), ErrorKind::UnknownHostKey);
        }
        assert!(!known_hosts.exists());
    }

    #[test]
    fn approved_keys_can_be_remembered_but_changed_keys_are_never_asked_about() {
        let known_hosts = known_hosts("approve-remember");
        let (params, route) = routed();
        let hops = hops(&params, &route);
        let (approver, asked) = approving(|error| HostKeyTrust::for_error(error, true));
        let check = |key: &PublicKey| {
            let (mut check, ..) =
                host_key_check(&hops[1], &known_hosts, &[], Some(Arc::clone(&approver)));
            check.check(key)
        };
        assert_eq!(check(&shared_key()), Ok(()));
        assert!(is_known(&known_hosts, TARGET));
        assert!(!is_known(&known_hosts, JUMP));
        let error = check(&other_key()).expect_err("a changed key was accepted");
        assert_eq!(error.kind(), ErrorKind::HostKeyChanged);
        assert_eq!(check(&shared_key()), Ok(()));
        assert_eq!(asked.lock().expect("poisoned").len(), 1);
        if let Some(directory) = known_hosts.parent() {
            std::fs::remove_dir_all(directory).expect("cleaning up failed");
        }
    }

    // Key types

    const P256: Algorithm = Algorithm::Ecdsa {
        curve: russh::keys::EcdsaCurve::NistP256,
    };

    struct Accepting;

    impl russh::server::Handler for Accepting {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> std::result::Result<russh::server::Auth, Self::Error> {
            Ok(russh::server::Auth::Accept)
        }
    }

    fn ecdsa_key() -> russh::keys::PrivateKey {
        russh::keys::PrivateKey::random(&mut russh::keys::key::safe_rng(), P256)
            .expect("generating the key failed")
    }

    fn password_server(keys: Vec<russh::keys::PrivateKey>) -> russh::server::Config {
        let mut config = russh::server::Config::default();
        config.keys = keys;
        config.methods = russh::MethodSet::from(&[MethodKind::Password][..]);
        config.auth_rejection_time = Duration::ZERO;
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        config
    }

    async fn serve(config: russh::server::Config) -> u16 {
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding failed");
        let port = listener.local_addr().expect("no address").port();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepting failed");
            if let Ok(session) = russh::server::run_stream(config, stream, Accepting).await {
                let _ = session.await;
            }
        });
        port
    }

    async fn connect_knowing(
        key: &PublicKey,
        server_keys: Vec<russh::keys::PrivateKey>,
        name: &str,
        approver: Option<HostKeyApprover>,
    ) -> Result<()> {
        let port = serve(password_server(server_keys)).await;
        connect_to(port, key, name, approver).await.map(|_| ())
    }

    async fn connect_to(
        port: u16,
        key: &PublicKey,
        name: &str,
        approver: Option<HostKeyApprover>,
    ) -> Result<SshLink> {
        let known_hosts = known_hosts(name);
        russh::keys::known_hosts::learn_known_hosts_path(TARGET, port, key, &known_hosts)
            .expect("learning the key failed");
        let params = ConnectionParams {
            protocol: Protocol::Sftp,
            host: TARGET.to_string(),
            port,
            username: "demo".to_string(),
            authentication: Authentication::Password(crate::test_support::test_password()),
        };
        let result = SshTarget::connect(
            &params,
            &Route::default(),
            &ConnectionOptions::default(),
            &known_hosts,
            &[],
            None,
            approver,
        )
        .await
        .map(|(_, link)| link);
        if let Some(directory) = known_hosts.parent() {
            std::fs::remove_dir_all(directory).expect("cleaning up failed");
        }
        result
    }

    #[test]
    fn known_key_types_are_preferred() {
        let preferred = client::Config::default().preferred.key;
        assert_eq!(known_types_first(&preferred, &[]), preferred.to_vec());
        let ecdsa = known_types_first(&preferred, &[P256]);
        assert_eq!(ecdsa[0], P256);
        assert_eq!(ecdsa[1], Algorithm::Ed25519);
        assert_eq!(ecdsa.len(), preferred.len());
        let rsa = known_types_first(&preferred, &[Algorithm::Rsa { hash: None }]);
        assert!(
            rsa[..3]
                .iter()
                .all(|algorithm| matches!(algorithm, Algorithm::Rsa { .. })),
            "{rsa:?}"
        );
        assert_eq!(rsa[3], Algorithm::Ed25519);
    }

    #[tokio::test]
    async fn a_server_proves_itself_with_the_known_key_type() {
        let ecdsa = ecdsa_key();
        let result = connect_knowing(
            ecdsa.public_key(),
            vec![server_key(), ecdsa.clone()],
            "known-type",
            None,
        )
        .await;
        assert_eq!(result, Ok(()));
    }

    #[tokio::test]
    async fn keys_of_another_type_count_as_changed_and_are_never_asked_about() {
        let (approver, asked) = approving(|error| HostKeyTrust::for_error(error, true));
        let error = connect_knowing(
            server_key().public_key(),
            vec![ecdsa_key()],
            "other-type",
            Some(approver),
        )
        .await
        .expect_err("a key of another type was accepted");
        assert_eq!(error.kind(), ErrorKind::HostKeyChanged);
        assert_eq!(error.hop(), None);
        assert!(asked.lock().expect("poisoned").is_empty());
        assert_eq!(HostKeyTrust::for_error(&error, true), None);
    }

    // Protocol

    #[tokio::test]
    async fn servers_that_only_accept_a_large_group_are_reached() {
        let key = server_key();
        let mut config = password_server(vec![key.clone()]);
        config.preferred.kex = Cow::Borrowed(&[kex::DH_G16_SHA512]);
        let port = serve(config).await;
        let result = connect_to(port, key.public_key(), "large-group", None).await;
        assert_eq!(result.map(|_| ()), Ok(()));
    }

    #[tokio::test]
    async fn channels_opened_by_the_server_are_refused() {
        let key = server_key();
        let config = Arc::new(password_server(vec![key.clone()]));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding failed");
        let port = listener.local_addr().expect("no address").port();
        let (signed_in, wait_for_sign_in) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepting failed");
            let session = russh::server::run_stream(config, stream, Accepting)
                .await
                .expect("the session failed");
            let handle = session.handle();
            tokio::spawn(session);
            wait_for_sign_in.await.expect("the sign-in failed");
            handle.channel_open_session().await.map(|_| ())
        });
        let link = connect_to(port, key.public_key(), "server-channel", None)
            .await
            .map_err(|error| error.to_string());
        assert!(link.is_ok(), "{:?}", link.err());
        signed_in.send(()).expect("the server stopped");
        let opened = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("the client did not answer")
            .expect("the server failed");
        assert!(
            matches!(opened, Err(russh::Error::ChannelOpenFailure(_))),
            "{opened:?}"
        );
    }

    // Closed connections

    const RELAY: &str = "Please login with relay_user[^method][,server_user]@host[:port]";

    struct Relay {
        handle: Arc<Mutex<Option<russh::server::Handle>>>,
    }

    impl russh::server::Handler for Relay {
        type Error = russh::Error;

        async fn auth_none(
            &mut self,
            _user: &str,
        ) -> std::result::Result<russh::server::Auth, Self::Error> {
            let handle = self.handle.lock().expect("poisoned").take();
            if let Some(handle) = handle {
                handle
                    .disconnect(
                        russh::Disconnect::IllegalUserName,
                        format!("{RELAY}\r\n\u{7}"),
                        String::new(),
                    )
                    .await?;
            }
            Ok(russh::server::Auth::reject())
        }
    }

    struct TwoPasswords {
        first: String,
        second: String,
        passed_first: bool,
        users: Arc<Mutex<Vec<String>>>,
    }

    impl russh::server::Handler for TwoPasswords {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            user: &str,
            password: &str,
        ) -> std::result::Result<russh::server::Auth, Self::Error> {
            self.users.lock().expect("poisoned").push(user.to_string());
            if !self.passed_first && password == self.first {
                self.passed_first = true;
                return Ok(russh::server::Auth::Reject {
                    proceed_with_methods: Some(russh::MethodSet::from(&[MethodKind::Password][..])),
                    partial_success: true,
                });
            }
            if self.passed_first && password == self.second {
                return Ok(russh::server::Auth::Accept);
            }
            Ok(russh::server::Auth::reject())
        }
    }

    struct Typed {
        answer: String,
        asked: Mutex<Vec<crate::PromptRequest>>,
    }

    impl Prompter for Typed {
        fn answer(&self, request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>> {
            self.asked.lock().expect("poisoned").push(request);
            let answer = self.answer.clone();
            Box::pin(async move { Some(vec![answer]) })
        }
    }

    fn typed(answer: String) -> Arc<Typed> {
        Arc::new(Typed {
            answer,
            asked: Mutex::new(Vec::new()),
        })
    }

    async fn two_password_server(
        first: &str,
        second: &str,
    ) -> (u16, HostKeyTrust, Arc<Mutex<Vec<String>>>) {
        let key = server_key();
        let trusted_fingerprint = fingerprint(key.public_key());
        let config = Arc::new(password_server(vec![key]));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding failed");
        let port = listener.local_addr().expect("no address").port();
        let users = Arc::new(Mutex::new(Vec::new()));
        let server = TwoPasswords {
            first: first.to_string(),
            second: second.to_string(),
            passed_first: false,
            users: Arc::clone(&users),
        };
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepting failed");
            let session = russh::server::run_stream(config, stream, server)
                .await
                .expect("the server did not start");
            let _ = session.await;
        });
        let trust = HostKeyTrust {
            address: HostAddress::new(TARGET, port),
            fingerprint: trusted_fingerprint,
            remember: false,
        };
        (port, trust, users)
    }

    #[tokio::test]
    async fn a_relay_with_two_passwords_signs_in() {
        let first = crate::test_support::test_password();
        let second = crate::test_support::test_password();
        let (port, trust, _) = two_password_server(&first, &second).await;
        let params = ConnectionParams {
            protocol: Protocol::Sftp,
            host: TARGET.to_string(),
            port,
            username: "relay,demo@files.example.test".to_string(),
            authentication: Authentication::Password(first),
        };
        let typed = typed(second);
        let prompter: SharedPrompter = Arc::clone(&typed) as SharedPrompter;
        let result = SshTarget::connect(
            &params,
            &Route::default(),
            &ConnectionOptions::default(),
            &known_hosts("two-passwords"),
            &[trust],
            Some(prompter),
            None,
        )
        .await;
        assert!(result.is_ok(), "{:?}", result.err());
        let asked = typed.asked.lock().expect("poisoned");
        assert_eq!(asked.len(), 1);
        assert_eq!(
            asked[0].fields[0].text,
            format!("relay,demo@files.example.test@{TARGET}:{port}'s password:")
        );
    }

    #[tokio::test]
    async fn relays_get_both_passwords_and_the_target_in_the_user_name() {
        let relay_password = crate::test_support::test_password();
        let target_password = crate::test_support::test_password();
        for saved in [true, false] {
            let (port, trust, users) = two_password_server(&relay_password, &target_password).await;
            let params = ConnectionParams {
                protocol: Protocol::Sftp,
                host: "files.example.test".to_string(),
                port: 22,
                username: "demo".to_string(),
                authentication: Authentication::Password(if saved {
                    target_password.clone()
                } else {
                    String::new()
                }),
            };
            let route = Route {
                relay: Some(crate::Relay {
                    host: TARGET.to_string(),
                    port,
                    username: "gate".to_string(),
                    authentication: Authentication::Password(relay_password.clone()),
                }),
                ..Route::default()
            };
            let typed = typed(target_password.clone());
            let prompter: SharedPrompter = Arc::clone(&typed) as SharedPrompter;
            let result = SshTarget::connect(
                &params,
                &route,
                &ConnectionOptions::default(),
                &known_hosts("relay"),
                &[trust],
                Some(prompter),
                None,
            )
            .await;
            assert!(result.is_ok(), "{:?}", result.err());
            let users = users.lock().expect("poisoned");
            assert_eq!(users.len(), 2);
            assert!(
                users
                    .iter()
                    .all(|user| user == "gate,demo@files.example.test")
            );
            let asked = typed.asked.lock().expect("poisoned");
            if saved {
                assert!(asked.is_empty());
            } else {
                assert_eq!(asked.len(), 1);
                assert_eq!(asked[0].host, format!("gate@{TARGET}:{port}"));
                assert_eq!(
                    asked[0].fields[0].text,
                    "demo@files.example.test's password:"
                );
            }
        }
    }

    #[test]
    fn unknown_relay_keys_name_the_relay() {
        let (params, _) = routed();
        let route = Route {
            relay: Some(crate::Relay {
                host: JUMP.to_string(),
                port: 22,
                username: "gate".to_string(),
                authentication: Authentication::Agent,
            }),
            ..Route::default()
        };
        let hops = hops(&params, &route);
        assert_eq!(hops.len(), 1);
        let (mut check, ..) = host_key_check(&hops[0], &known_hosts("relay-key"), &[], None);
        let error = check.check(&shared_key()).expect_err("trusted");
        assert_eq!(error.kind(), ErrorKind::UnknownHostKey);
        assert_eq!(error.hop(), Some(format!("gate@{JUMP}").as_str()));
    }

    fn server_key() -> russh::keys::PrivateKey {
        let pair = russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]);
        russh::keys::PrivateKey::new(
            russh::keys::ssh_key::private::KeypairData::Ed25519(pair),
            "",
        )
        .expect("invalid server key")
    }

    #[tokio::test]
    async fn the_reason_of_a_closing_server_is_shown() {
        let key = server_key();
        let trusted_fingerprint = fingerprint(key.public_key());
        let mut config = russh::server::Config::default();
        config.keys = vec![key];
        config.auth_rejection_time = Duration::ZERO;
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding failed");
        let port = listener.local_addr().expect("no address").port();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepting failed");
            let slot = Arc::new(Mutex::new(None));
            let relay = Relay {
                handle: Arc::clone(&slot),
            };
            let session = russh::server::run_stream(config, stream, relay)
                .await
                .expect("the server did not start");
            *slot.lock().expect("poisoned") = Some(session.handle());
            let _ = session.await;
        });
        let params = ConnectionParams {
            protocol: Protocol::Sftp,
            host: TARGET.to_string(),
            port,
            username: "demo".to_string(),
            authentication: Authentication::Password(crate::test_support::test_password()),
        };
        let trust = HostKeyTrust {
            address: HostAddress::new(TARGET, port),
            fingerprint: trusted_fingerprint,
            remember: false,
        };
        let known_hosts = known_hosts("closing");
        let Err(error) = SshTarget::connect(
            &params,
            &Route::default(),
            &ConnectionOptions::default(),
            &known_hosts,
            &[trust],
            None,
            None,
        )
        .await
        else {
            panic!("connected to a closing server");
        };
        assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
        assert_eq!(
            error.detail(),
            format!("demo@{TARGET}:{port}: {SERVER_CLOSED}: {RELAY}")
        );
        assert_eq!(error.hop(), None);
    }

    #[test]
    fn closing_jump_hosts_are_named_and_other_errors_stay() {
        let slot = |message: Option<&str>| Arc::new(Mutex::new(message.map(str::to_string)));
        let farewells = [
            Farewell {
                label: "relay@bastion.test".to_string(),
                is_target: false,
                message: slot(Some("go away")),
            },
            Farewell {
                label: "demo@target.test".to_string(),
                is_target: true,
                message: slot(None),
            },
        ];
        let failed = Error::new(
            ErrorKind::ConnectionFailed,
            "target.test: Channel send error",
        );
        let explained = explain_closed(failed, &farewells);
        assert_eq!(
            explained.detail(),
            format!("relay@bastion.test: {SERVER_CLOSED}: go away")
        );
        assert_eq!(explained.hop(), Some("relay@bastion.test"));
        let refused = Error::new(ErrorKind::AuthenticationFailed, "demo@target.test");
        assert_eq!(explain_closed(refused.clone(), &farewells), refused);
        let quiet = Error::new(ErrorKind::ConnectionFailed, "target.test: Disconnected");
        assert_eq!(explain_closed(quiet.clone(), &farewells[1..]), quiet);
        assert_eq!(clean_farewell(" a\r\n\tb \u{7}"), Some("a b".to_string()));
        assert_eq!(clean_farewell("\r\n"), None);
        assert_eq!(
            clean_farewell("bye\u{202E}olleh\u{2069}"),
            Some("bye olleh".to_string())
        );
        assert_eq!(
            clean_farewell(&"x".repeat(400)).map(|text| text.len()),
            Some(300)
        );
    }

    // Failed connections

    const SHORT: Option<Duration> = Some(Duration::from_millis(300));

    fn local_target(port: u16) -> ConnectionParams {
        ConnectionParams {
            protocol: Protocol::Sftp,
            host: TARGET.to_string(),
            port,
            username: "demo".to_string(),
            authentication: Authentication::Agent,
        }
    }

    // Windows only gives up on a refused connection after about two seconds.
    async fn failed_connect(
        params: &ConnectionParams,
        route: &Route,
        timeout: Option<Duration>,
        name: &str,
    ) -> Error {
        let options = ConnectionOptions {
            connect_timeout: timeout,
            ..ConnectionOptions::default()
        };
        let known_hosts = known_hosts(name);
        let attempt = SshTarget::connect(params, route, &options, &known_hosts, &[], None, None);
        let Err(error) = tokio::time::timeout(Duration::from_secs(30), attempt)
            .await
            .expect("the connection attempt did not end")
        else {
            panic!("connected to {name}");
        };
        error
    }

    #[tokio::test]
    async fn refused_connections_name_the_target_address() {
        let port = closed_port();
        let error = failed_connect(&local_target(port), &Route::default(), None, "refused").await;
        assert_eq!(error.reason(), Some(Reason::Refused), "{error}");
        assert_eq!(error.address(), Some(&HostAddress::new(TARGET, port)));
        assert_eq!(error.hop(), None);
    }

    #[tokio::test]
    async fn silent_servers_time_out_with_their_address() {
        let (_listener, port) = silent_listener();
        let error = failed_connect(&local_target(port), &Route::default(), SHORT, "silent").await;
        assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
        assert_eq!(error.reason(), Some(Reason::TimedOut), "{error}");
        assert_eq!(error.address(), Some(&HostAddress::new(TARGET, port)));
        assert_eq!(error.hop(), None);
    }

    #[tokio::test]
    async fn a_silent_jump_host_is_named_as_the_hop_that_timed_out() {
        let (_listener, port) = silent_listener();
        let jump = JumpHost {
            host: TARGET.to_string(),
            port,
            username: "hop".to_string(),
            authentication: Authentication::Agent,
        };
        let route = Route {
            proxy: None,
            jump_hosts: vec![jump.clone()],
            relay: None,
        };
        let target = ConnectionParams {
            host: "files.example.test".to_string(),
            ..local_target(22)
        };
        let error = failed_connect(&target, &route, SHORT, "silent-jump").await;
        assert_eq!(error.reason(), Some(Reason::TimedOut), "{error}");
        assert_eq!(error.address(), Some(&HostAddress::new(TARGET, port)));
        assert_eq!(error.hop(), Some(jump.label().as_str()));
    }

    // Methods

    #[test]
    fn method_sets_and_prompts_are_translated() {
        let set = russh::MethodSet::from(
            [MethodKind::PublicKey, MethodKind::KeyboardInteractive].as_slice(),
        );
        assert_eq!(
            methods(&set),
            Methods {
                known: true,
                password: false,
                keyboard: true,
            }
        );
        assert_eq!(methods(&russh::MethodSet::empty()), Methods::default());
        let asked = step(KeyboardInteractiveAuthResponse::InfoRequest {
            name: "otp".to_string(),
            instructions: "Enter the code".to_string(),
            prompts: vec![russh::client::Prompt {
                prompt: "Code: ".to_string(),
                echo: false,
            }],
        });
        assert_eq!(
            asked,
            Step::Ask {
                name: "otp".to_string(),
                instruction: "Enter the code".to_string(),
                fields: vec![PromptField {
                    text: "Code: ".to_string(),
                    echo: false,
                }],
            }
        );
        assert_eq!(
            step(KeyboardInteractiveAuthResponse::Success),
            Step::Done(Outcome::Success)
        );
    }

    #[tokio::test]
    async fn keys_load_off_the_runtime_and_report_errors() {
        let folder =
            std::env::temp_dir().join(format!("hoplix-ssh-key-load-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("id_ed25519");
        let passphrase = crate::test_support::test_password();
        let generated = crate::generate_key(&path, "demo", Some(passphrase.as_str()), false)
            .expect("generating the key failed");
        let key = load_key(path.clone(), Some(passphrase))
            .await
            .expect("loading failed");
        assert_eq!(fingerprint(key.public_key()), generated.fingerprint);
        let wrong = load_key(path.clone(), Some(crate::test_support::test_password()))
            .await
            .expect_err("a wrong passphrase was accepted");
        assert_eq!(wrong.kind(), ErrorKind::InvalidKey);
        let missing = load_key(folder.join("missing"), None)
            .await
            .expect_err("a missing key was loaded");
        assert_eq!(missing.kind(), ErrorKind::InvalidKey);
        assert!(missing.detail().contains("missing"), "{}", missing.detail());
        std::fs::remove_dir_all(folder).expect("cleaning up failed");
    }

    #[tokio::test(start_paused = true)]
    async fn prompts_pause_the_connect_timeout() {
        struct Slow;
        impl Prompter for Slow {
            fn answer(&self, _request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>> {
                Box::pin(async {
                    tokio::time::sleep(Duration::from_secs(120)).await;
                    Some(Vec::new())
                })
            }
        }
        let deadline = Arc::new(Mutex::new(Instant::now() + Duration::from_secs(20)));
        let prompter = PausingPrompter {
            inner: Arc::new(Slow),
            deadline: Arc::clone(&deadline),
        };
        let request = PromptRequest {
            host: "demo@example.test".to_string(),
            jump: false,
            name: String::new(),
            instruction: String::new(),
            fields: Vec::new(),
            repeated: false,
        };
        let started = Instant::now();
        assert_eq!(prompter.answer(request).await, Some(Vec::new()));
        let left = deadline.lock().expect("poisoned").duration_since(started);
        assert_eq!(left, Duration::from_secs(140));
    }
}
