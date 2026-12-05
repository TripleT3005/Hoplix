use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::{
    ConnectionOptions, Error, ErrorKind, FileSystem, Result, Route, TrustStore, connect_via_with,
};

// Constants

pub const ANONYMOUS_USER: &str = "anonymous";
pub const ANONYMOUS_PASSWORD: &str = "anonymous@";
const SCP_SCHEME: &str = "scp";

// Bytes to percent-encode; the RFC 3986 unreserved characters always stay as they are.
pub(crate) const ESCAPE_ALL_BUT_UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
pub(crate) const ESCAPE_ALL_BUT_UNRESERVED_AND_SLASH: &AsciiSet =
    &ESCAPE_ALL_BUT_UNRESERVED.remove(b'/');
const ESCAPE_IN_USER: &AsciiSet = &ESCAPE_ALL_BUT_UNRESERVED
    .remove(b'!')
    .remove(b'$')
    .remove(b'&')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'*')
    .remove(b'+')
    .remove(b',')
    .remove(b';')
    .remove(b'=');
const ESCAPE_IN_URL_PATH: &AsciiSet = &ESCAPE_IN_USER.remove(b'/').remove(b':').remove(b'@');

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Protocol {
    #[default]
    Sftp,
    Ftp,
    FtpsExplicit,
    FtpsImplicit,
    WebDav,
    WebDavs,
    S3,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Authentication {
    Password(String),
    KeyFile {
        path: PathBuf,
        passphrase: Option<String>,
    },
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionParams {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub authentication: Authentication,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAddress {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyTrust {
    pub address: HostAddress,
    pub fingerprint: String,
    pub remember: bool,
}

impl HostAddress {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    pub fn is(&self, host: &str, port: u16) -> bool {
        self.port == port && self.host.eq_ignore_ascii_case(host)
    }
}

pub type HostKeyApprover = Arc<dyn Fn(&Error) -> Option<HostKeyTrust> + Send + Sync>;

impl HostKeyTrust {
    pub fn for_error(error: &Error, remember: bool) -> Option<Self> {
        if !matches!(
            error.kind(),
            ErrorKind::UnknownHostKey | ErrorKind::UntrustedCertificate
        ) {
            return None;
        }
        Some(Self {
            address: error.address()?.clone(),
            fingerprint: error.detail().to_string(),
            remember,
        })
    }

    pub fn applies_to(&self, host: &str, port: u16, fingerprint: &str) -> bool {
        self.address.is(host, port) && self.fingerprint == fingerprint
    }

    pub fn answers(&self, error: &Error) -> bool {
        error
            .address()
            .is_some_and(|address| self.applies_to(&address.host, address.port, error.detail()))
    }
}

impl Protocol {
    pub const ALL: [Self; 7] = [
        Self::Sftp,
        Self::Ftp,
        Self::FtpsExplicit,
        Self::FtpsImplicit,
        Self::WebDav,
        Self::WebDavs,
        Self::S3,
    ];

    pub fn default_port(self) -> u16 {
        match self {
            Self::Sftp => 22,
            Self::Ftp | Self::FtpsExplicit => 21,
            Self::FtpsImplicit => 990,
            Self::WebDav => 80,
            Self::WebDavs => 443,
            Self::S3 => 443,
        }
    }

    pub fn scheme(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::Ftp => "ftp",
            Self::FtpsExplicit => "ftpes",
            Self::FtpsImplicit => "ftps",
            Self::WebDav => "dav",
            Self::WebDavs => "davs",
            Self::S3 => "s3",
        }
    }

    // Sites and connections saved with SCP, which Hoplix no longer offers, connect over SFTP
    // with the same SSH sign-in.
    pub(crate) fn from_saved_scheme(scheme: &str) -> Option<Self> {
        if scheme == SCP_SCHEME {
            return Some(Self::Sftp);
        }
        Self::ALL
            .into_iter()
            .find(|protocol| protocol.scheme() == scheme)
    }

    pub fn is_encrypted(self) -> bool {
        !matches!(self, Self::Ftp | Self::WebDav)
    }

    pub fn is_ftp(self) -> bool {
        matches!(self, Self::Ftp | Self::FtpsExplicit | Self::FtpsImplicit)
    }

    pub fn supports_anonymous(self) -> bool {
        self.is_ftp()
    }

    pub fn is_webdav(self) -> bool {
        matches!(self, Self::WebDav | Self::WebDavs)
    }

    pub fn supports_key_files(self) -> bool {
        self.uses_ssh()
    }

    pub fn uses_ssh(self) -> bool {
        self == Self::Sftp
    }

    pub fn uses_tls(self) -> bool {
        matches!(
            self,
            Self::FtpsExplicit | Self::FtpsImplicit | Self::WebDavs
        )
    }

    pub fn is_s3(self) -> bool {
        self == Self::S3
    }
}

impl Authentication {
    pub fn anonymous() -> Self {
        Self::Password(ANONYMOUS_PASSWORD.to_string())
    }
}

impl ConnectionParams {
    pub fn is_anonymous(&self) -> bool {
        self.protocol.supports_anonymous()
            && self.username == ANONYMOUS_USER
            && self.authentication == Authentication::anonymous()
    }

    pub fn label(&self) -> String {
        if self.protocol.is_s3() {
            return self.host.clone();
        }
        if self.port == self.protocol.default_port() {
            format!("{}@{}", self.username, self.host)
        } else {
            format!("{}@{}:{}", self.username, self.host, self.port)
        }
    }

    pub fn url(&self, path: &str) -> String {
        let host = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let port = if self.port == self.protocol.default_port() {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        let path = if path.starts_with('/') {
            encode_url_path(path)
        } else {
            format!("/{}", encode_url_path(path))
        };
        if self.protocol.is_s3() || self.is_anonymous() {
            return format!("{}://{host}{port}{path}", self.protocol.scheme());
        }
        format!(
            "{}://{}@{host}{port}{path}",
            self.protocol.scheme(),
            utf8_percent_encode(&self.username, ESCAPE_IN_USER)
        )
    }
}

// URLs

pub fn encode_url_path(path: &str) -> String {
    utf8_percent_encode(path, ESCAPE_IN_URL_PATH).to_string()
}

impl fmt::Debug for Authentication {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password(_) => formatter.write_str("Password(***)"),
            Self::KeyFile { path, passphrase } => formatter
                .debug_struct("KeyFile")
                .field("path", path)
                .field("passphrase", &passphrase.as_ref().map(|_| "***"))
                .finish(),
            Self::Agent => formatter.write_str("Agent"),
        }
    }
}

// Connecting

pub async fn connect(
    params: &ConnectionParams,
    trust_store: &TrustStore,
    trust: Option<HostKeyTrust>,
) -> Result<Arc<dyn FileSystem>> {
    connect_with(params, &ConnectionOptions::default(), trust_store, trust).await
}

pub async fn connect_with(
    params: &ConnectionParams,
    options: &ConnectionOptions,
    trust_store: &TrustStore,
    trust: Option<HostKeyTrust>,
) -> Result<Arc<dyn FileSystem>> {
    let trusted: Vec<HostKeyTrust> = trust.into_iter().collect();
    connect_via_with(params, &Route::default(), options, trust_store, &trusted).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_password;

    fn params(port: u16, authentication: Authentication) -> ConnectionParams {
        ConnectionParams {
            protocol: Protocol::Sftp,
            host: "example.test".to_string(),
            port,
            username: "demo".to_string(),
            authentication,
        }
    }

    #[test]
    fn labels_hide_the_default_port() {
        let password = Authentication::Password(test_password());
        assert_eq!(params(22, password.clone()).label(), "demo@example.test");
        assert_eq!(params(2222, password).label(), "demo@example.test:2222");
    }

    #[test]
    fn urls_name_user_host_and_path_but_no_secret() {
        let secret = test_password();
        let sftp = params(22, Authentication::Password(secret.clone()));
        assert_eq!(
            sftp.url("/var/www/a b#1.txt"),
            "sftp://demo@example.test/var/www/a%20b%231.txt"
        );
        let mut ftp = params(2121, Authentication::Password(secret.clone()));
        ftp.protocol = Protocol::FtpsImplicit;
        ftp.username = "web:admin@site".to_string();
        ftp.host = "::1".to_string();
        let url = ftp.url("Grüße");
        assert_eq!(url, "ftps://web%3Aadmin%40site@[::1]:2121/Gr%C3%BC%C3%9Fe");
        assert!(!url.contains(&secret) && !sftp.url("/").contains(&secret));
        assert_eq!(encode_url_path("/a:b@c/~d"), "/a:b@c/~d");
        let mut s3 = params(443, Authentication::Password(secret.clone()));
        s3.protocol = Protocol::S3;
        s3.username = "demo-access".to_string();
        s3.host = "s3.example.test".to_string();
        assert_eq!(s3.url("/a b"), "s3://s3.example.test/a%20b");
        assert_eq!(s3.label(), "s3.example.test");
        assert!(!s3.url("/").contains("demo-access") && !s3.label().contains("demo-access"));
    }

    #[test]
    fn anonymous_ftp_urls_leave_out_the_user() {
        let mut ftp = params(21, Authentication::anonymous());
        ftp.protocol = Protocol::Ftp;
        ftp.username = ANONYMOUS_USER.to_string();
        assert!(ftp.is_anonymous());
        assert_eq!(ftp.url("/pub/a b"), "ftp://example.test/pub/a%20b");
        ftp.protocol = Protocol::FtpsImplicit;
        assert_eq!(ftp.url("/"), "ftps://example.test:21/");
        ftp.protocol = Protocol::Sftp;
        assert!(!ftp.is_anonymous());
        assert_eq!(ftp.url("/"), "sftp://anonymous@example.test:21/");
        ftp.protocol = Protocol::Ftp;
        ftp.authentication = Authentication::Password(test_password());
        assert!(!ftp.is_anonymous());
        assert!(ftp.url("/").starts_with("ftp://anonymous@"));
        assert!(Protocol::FtpsExplicit.supports_anonymous());
        assert!(!Protocol::WebDavs.supports_anonymous() && !Protocol::S3.supports_anonymous());
    }

    #[test]
    fn protocols_know_ports_and_schemes() {
        let ports: Vec<u16> = Protocol::ALL.iter().map(|p| p.default_port()).collect();
        assert_eq!(ports, [22, 21, 21, 990, 80, 443, 443]);
        let schemes: Vec<&str> = Protocol::ALL.iter().map(|p| p.scheme()).collect();
        assert_eq!(
            schemes,
            ["sftp", "ftp", "ftpes", "ftps", "dav", "davs", "s3"]
        );
        assert!(!Protocol::Ftp.is_encrypted() && !Protocol::WebDav.is_encrypted());
        assert!(Protocol::WebDavs.is_encrypted() && Protocol::WebDavs.uses_tls());
        assert!(Protocol::WebDav.is_webdav() && !Protocol::WebDav.is_ftp());
        assert!(Protocol::FtpsExplicit.is_ftp() && !Protocol::Sftp.is_ftp());
        assert!(Protocol::S3.is_s3() && Protocol::S3.is_encrypted());
        assert!(!Protocol::S3.supports_key_files() && !Protocol::S3.uses_tls());
        assert!(!Protocol::S3.is_ftp() && !Protocol::S3.is_webdav());
        assert!(Protocol::Sftp.uses_ssh() && !Protocol::S3.uses_ssh());
        assert_eq!(Protocol::from_saved_scheme("davs"), Some(Protocol::WebDavs));
        assert_eq!(Protocol::from_saved_scheme("scp"), Some(Protocol::Sftp));
        assert_eq!(Protocol::from_saved_scheme("gopher"), None);
        assert!(Protocol::FtpsImplicit.is_encrypted() && Protocol::FtpsImplicit.uses_tls());
        assert!(!Protocol::Sftp.uses_tls() && Protocol::Sftp.supports_key_files());
        assert!(!Protocol::FtpsExplicit.supports_key_files());
    }

    #[test]
    fn trusts_are_built_from_errors_and_bound_to_their_address() {
        let error = Error::new(ErrorKind::UnknownHostKey, "SHA256:abc").at_address("Jump.test", 22);
        let trust = HostKeyTrust::for_error(&error, true).expect("no trust");
        assert_eq!(
            trust,
            HostKeyTrust {
                address: HostAddress::new("Jump.test", 22),
                fingerprint: "SHA256:abc".to_string(),
                remember: true,
            }
        );
        assert!(trust.answers(&error));
        assert!(trust.applies_to("jump.TEST", 22, "SHA256:abc"));
        assert!(!trust.applies_to("jump.test", 2222, "SHA256:abc"));
        assert!(!trust.applies_to("target.test", 22, "SHA256:abc"));
        assert!(!trust.applies_to("jump.test", 22, "SHA256:other"));
        let target =
            Error::new(ErrorKind::UnknownHostKey, "SHA256:abc").at_address("target.test", 22);
        assert!(!trust.answers(&target));

        let unbound = Error::new(ErrorKind::UnknownHostKey, "SHA256:abc");
        assert_eq!(HostKeyTrust::for_error(&unbound, false), None);
        let failed = Error::new(ErrorKind::ConnectionFailed, "x").at_address("jump.test", 22);
        assert_eq!(HostKeyTrust::for_error(&failed, false), None);
    }

    #[test]
    fn debug_output_hides_secrets() {
        let password = test_password();
        let output = format!(
            "{:?}",
            params(22, Authentication::Password(password.clone()))
        );
        assert!(!output.contains(&password));
        let passphrase = test_password();
        let output = format!(
            "{:?}",
            Authentication::KeyFile {
                path: PathBuf::from("id"),
                passphrase: Some(passphrase.clone())
            }
        );
        assert!(!output.contains(&passphrase));
    }
}
