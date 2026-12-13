use std::fmt;
use std::io;

use crate::connection::HostAddress;

// Types

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    NotFound,
    PermissionDenied,
    NotADirectory,
    AlreadyExists,
    DirectoryNotEmpty,
    ConnectionFailed,
    AuthenticationFailed,
    InvalidKey,
    UnknownHostKey,
    HostKeyChanged,
    UntrustedCertificate,
    CertificateChanged,
    WrongMasterPassword,
    VaultLocked,
    SecretStorage,
    ChecksumMismatch,
    InsufficientStorage,
    InvalidName,
    SameFile,
    Unsupported,
    Other,
}

/// Why there is no connection, as far as Hoplix can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    TimedOut,
    Refused,
    HostNotFound,
    Unreachable,
    NotConnected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    detail: String,
    hop: Option<String>,
    address: Option<Box<HostAddress>>,
    reason: Option<Reason>,
}

// Construction

impl Error {
    pub fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            hop: None,
            address: None,
            reason: None,
        }
    }

    pub fn at_hop(mut self, hop: impl Into<String>) -> Self {
        self.hop = Some(hop.into());
        self
    }

    pub fn at_address(mut self, host: impl Into<String>, port: u16) -> Self {
        self.address = Some(Box::new(HostAddress::new(host, port)));
        self
    }

    pub fn because(mut self, reason: Reason) -> Self {
        self.reason = Some(reason);
        self
    }

    pub(crate) fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    // Connection failures

    pub fn timed_out(host: &str, port: u16) -> Self {
        let address = HostAddress::new(host, port);
        Self::new(ErrorKind::ConnectionFailed, format!("{address}: timed out"))
            .at_address(host, port)
            .because(Reason::TimedOut)
    }

    pub(crate) fn from_lookup(error: &io::Error, host: &str, port: u16) -> Self {
        Self::new(ErrorKind::ConnectionFailed, format!("{host}: {error}"))
            .at_address(host, port)
            .because(Reason::HostNotFound)
    }

    pub(crate) fn from_connect(error: &io::Error, host: &str, port: u16) -> Self {
        let address = HostAddress::new(host, port);
        let failed = Self::new(ErrorKind::ConnectionFailed, format!("{address}: {error}"))
            .at_address(host, port);
        match error.kind() {
            io::ErrorKind::TimedOut => failed.because(Reason::TimedOut),
            io::ErrorKind::ConnectionRefused => failed.because(Reason::Refused),
            io::ErrorKind::HostUnreachable
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::NetworkDown => failed.because(Reason::Unreachable),
            _ => failed,
        }
    }

    pub fn from_io(error: &io::Error, path: &str) -> Self {
        if let Some(inner) = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<Self>())
        {
            return inner.clone();
        }
        let kind = match error.kind() {
            io::ErrorKind::NotFound => ErrorKind::NotFound,
            io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
            io::ErrorKind::NotADirectory => ErrorKind::NotADirectory,
            io::ErrorKind::AlreadyExists => ErrorKind::AlreadyExists,
            io::ErrorKind::DirectoryNotEmpty => ErrorKind::DirectoryNotEmpty,
            io::ErrorKind::StorageFull
            | io::ErrorKind::QuotaExceeded
            | io::ErrorKind::FileTooLarge => ErrorKind::InsufficientStorage,
            _ => ErrorKind::Other,
        };
        let detail = if kind == ErrorKind::Other {
            format!("{path}: {error}")
        } else {
            path.to_string()
        };
        Self::new(kind, detail)
    }

    // Accessors

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn hop(&self) -> Option<&str> {
        self.hop.as_deref()
    }

    pub fn address(&self) -> Option<&HostAddress> {
        self.address.as_deref()
    }

    pub fn reason(&self) -> Option<Reason> {
        self.reason
    }
}

// Traits

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_keep_the_path() {
        let error = Error::from_io(&io::Error::from(io::ErrorKind::NotFound), "/missing");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert_eq!(error.detail(), "/missing");
    }

    #[test]
    fn a_full_disk_or_quota_means_insufficient_storage() {
        for kind in [
            io::ErrorKind::StorageFull,
            io::ErrorKind::QuotaExceeded,
            io::ErrorKind::FileTooLarge,
        ] {
            let error = Error::from_io(&io::Error::from(kind), "/big.bin");
            assert_eq!(error.kind(), ErrorKind::InsufficientStorage, "{kind:?}");
            assert_eq!(error.detail(), "/big.bin");
        }
    }

    #[test]
    fn other_io_errors_include_the_reason() {
        let error = Error::from_io(&io::Error::other("disk on fire"), "/data");
        assert_eq!(error.kind(), ErrorKind::Other);
        assert_eq!(error.detail(), "/data: disk on fire");
    }

    #[test]
    fn wrapped_errors_keep_their_kind() {
        let inner = Error::new(ErrorKind::InsufficientStorage, "/big.bin");
        let error = Error::from_io(&io::Error::other(inner.clone()), "/other");
        assert_eq!(error, inner);
    }

    #[test]
    fn errors_can_name_the_hop_that_failed() {
        let error = Error::new(ErrorKind::UnknownHostKey, "SHA256:abc");
        assert_eq!(error.hop(), None);
        let error = error.at_hop("jump@bastion.test");
        assert_eq!(error.hop(), Some("jump@bastion.test"));
        assert_eq!(error.detail(), "SHA256:abc");
    }

    #[test]
    fn connect_errors_name_the_address_and_the_reason() {
        let cases = [
            (io::ErrorKind::ConnectionRefused, Some(Reason::Refused)),
            (io::ErrorKind::TimedOut, Some(Reason::TimedOut)),
            (io::ErrorKind::HostUnreachable, Some(Reason::Unreachable)),
            (io::ErrorKind::NetworkUnreachable, Some(Reason::Unreachable)),
            (io::ErrorKind::NetworkDown, Some(Reason::Unreachable)),
            (io::ErrorKind::ConnectionReset, None),
        ];
        for (kind, reason) in cases {
            let error = Error::from_connect(&io::Error::from(kind), "files.test", 2222);
            assert_eq!(error.kind(), ErrorKind::ConnectionFailed, "{kind:?}");
            assert_eq!(error.reason(), reason, "{kind:?}");
            assert_eq!(
                error.address(),
                Some(&HostAddress::new("files.test", 2222)),
                "{kind:?}"
            );
            assert!(
                error.detail().starts_with("files.test:2222: "),
                "{kind:?}: {error}"
            );
        }
        let ipv6 = Error::from_connect(&io::Error::from(io::ErrorKind::TimedOut), "::1", 22);
        assert!(ipv6.detail().starts_with("[::1]:22: "), "{ipv6}");
    }

    #[test]
    fn timeouts_and_unknown_names_have_their_own_reason() {
        let late = Error::timed_out("files.test", 21);
        assert_eq!(late.kind(), ErrorKind::ConnectionFailed);
        assert_eq!(late.reason(), Some(Reason::TimedOut));
        assert_eq!(late.address(), Some(&HostAddress::new("files.test", 21)));
        assert_eq!(late.detail(), "files.test:21: timed out");
        let unknown = Error::from_lookup(&io::Error::other("no such host"), "files.test", 22);
        assert_eq!(unknown.reason(), Some(Reason::HostNotFound));
        assert_eq!(unknown.detail(), "files.test: no such host");
        assert_eq!(Error::new(ErrorKind::ConnectionFailed, "x").reason(), None);
    }

    #[test]
    fn wrapped_errors_keep_their_reason() {
        let inner = Error::timed_out("files.test", 22).at_hop("socks5://proxy.test:1080");
        assert_eq!(
            Error::from_io(&io::Error::other(inner.clone()), "/x"),
            inner
        );
    }

    #[test]
    fn errors_can_name_the_address_that_was_checked() {
        let error = Error::new(ErrorKind::UnknownHostKey, "SHA256:abc");
        assert_eq!(error.address(), None);
        let error = error.at_address("bastion.test", 2222);
        assert_eq!(
            error.address(),
            Some(&HostAddress::new("bastion.test", 2222))
        );
        assert_eq!(error.detail(), "SHA256:abc");
        assert_eq!(error.to_string(), "UnknownHostKey: SHA256:abc");
    }
}
