use std::borrow::Cow;

use hoplix_core::{ANONYMOUS_USER, Protocol};
use percent_encoding::percent_decode_str;

// Constants

const SITE_SCHEME: &str = "site";
const MISSING_USER: &str = "missing user name in the address";
const INVALID_ADDRESS: &str = "invalid address, write IPv6 addresses as [::1]:port";
pub(crate) const PASSWORD_IN_ADDRESS: &str = "do not put a password into the address, use --password-env <name> (write : in a user name as %3A)";

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Local(String),
    Remote(RemoteTarget),
    Site(SiteTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteTarget {
    pub reference: String,
    pub path: Option<RemotePath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTarget {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub path: RemotePath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemotePath {
    Home(String),
    Absolute(String),
}

// Parsing

impl Target {
    pub fn parse(text: &str) -> Result<Self, String> {
        let Some((scheme, rest)) = text.split_once("://") else {
            return Ok(Self::Local(text.to_string()));
        };
        if scheme.eq_ignore_ascii_case(SITE_SCHEME) {
            return SiteTarget::parse(rest).map(Self::Site);
        }
        let protocol = Protocol::ALL
            .into_iter()
            .find(|protocol| protocol.scheme().eq_ignore_ascii_case(scheme))
            .ok_or_else(|| with_word("unsupported protocol", scheme))?;
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        if protocol.is_s3() {
            return Self::parse_s3(authority, path);
        }
        let (username, address) = match authority.rsplit_once('@') {
            Some((username, _)) if username.contains(':') => {
                return Err(PASSWORD_IN_ADDRESS.to_string());
            }
            Some((username, address)) => (decode(username)?, address),
            None if !protocol.supports_key_files() => (ANONYMOUS_USER.to_string(), authority),
            None => return Err(MISSING_USER.to_string()),
        };
        if username.is_empty() {
            return Err(MISSING_USER.to_string());
        }
        let (host, port) = split_host_port(address, protocol.default_port())?;
        if host.is_empty() {
            return Err("missing host in the address".to_string());
        }
        let path = RemotePath::parse(&decode(path)?);
        Ok(Self::Remote(RemoteTarget {
            protocol,
            host,
            port,
            username,
            path,
        }))
    }
}

impl Target {
    fn parse_s3(bucket: &str, path: &str) -> Result<Self, String> {
        if bucket.contains('@') {
            return Err(
                "do not put credentials into s3:// addresses, use --access-key and --secret-env"
                    .to_string(),
            );
        }
        let bucket = decode(bucket)?;
        if !hoplix_core::is_valid_bucket(&bucket) {
            return Err("invalid bucket name in the address".to_string());
        }
        let path = decode(path)?;
        let path = if path.is_empty() {
            "/".to_string()
        } else {
            path
        };
        Ok(Self::Remote(RemoteTarget {
            protocol: Protocol::S3,
            host: bucket,
            port: Protocol::S3.default_port(),
            username: String::new(),
            path: RemotePath::Absolute(path),
        }))
    }
}

impl SiteTarget {
    fn parse(rest: &str) -> Result<Self, String> {
        let (reference, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let reference = decode(reference)?;
        if reference.trim().is_empty() {
            return Err("missing site name after site://".to_string());
        }
        let path = decode(path)?;
        Ok(Self {
            reference,
            path: (!path.is_empty() && path != "/").then(|| RemotePath::parse(&path)),
        })
    }
}

impl RemotePath {
    pub fn parse(path: &str) -> Self {
        if path.is_empty() || path == "/~" {
            Self::Home(String::new())
        } else if let Some(relative) = path.strip_prefix("/~/") {
            Self::Home(relative.to_string())
        } else {
            Self::Absolute(path.to_string())
        }
    }

    pub fn from_site(path: &str) -> Self {
        if path.starts_with('/') {
            Self::Absolute(path.to_string())
        } else {
            Self::Home(path.to_string())
        }
    }
}

impl RemoteTarget {
    pub fn same_server(&self, other: &Self) -> bool {
        self.protocol == other.protocol
            && self.host.eq_ignore_ascii_case(&other.host)
            && self.port == other.port
            && self.username == other.username
    }
}

// Helpers

pub(crate) fn with_word(message: &str, word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+-".contains(character));
    if plain {
        format!("{message}: {word}")
    } else {
        message.to_string()
    }
}

pub(crate) fn split_host_port(address: &str, default_port: u16) -> Result<(String, u16), String> {
    let parse_port = |port: &str| {
        port.parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| "invalid port, use a number from 1 to 65535".to_string())
    };
    if let Some(rest) = address.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| INVALID_ADDRESS.to_string())?;
        let port = match after.strip_prefix(':') {
            Some(port) => parse_port(port)?,
            None if after.is_empty() => default_port,
            None => return Err(INVALID_ADDRESS.to_string()),
        };
        return Ok((host.to_string(), port));
    }
    match address.rsplit_once(':') {
        Some((host, _)) if host.contains(':') => Err(INVALID_ADDRESS.to_string()),
        Some((host, port)) => Ok((host.to_string(), parse_port(port)?)),
        None => Ok((address.to_string(), default_port)),
    }
}

fn decode(text: &str) -> Result<String, String> {
    let escapes_are_valid = text.split('%').skip(1).all(|rest| {
        rest.get(..2)
            .is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
    });
    if !escapes_are_valid {
        return Err("invalid escape in the address (write % as %25)".to_string());
    }
    percent_decode_str(text)
        .decode_utf8()
        .map(Cow::into_owned)
        .map_err(|_| "invalid UTF-8 in the address".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(text: &str) -> RemoteTarget {
        match Target::parse(text) {
            Ok(Target::Remote(target)) => target,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn plain_paths_are_local() {
        assert_eq!(
            Target::parse("C:\\data\\file.txt"),
            Ok(Target::Local("C:\\data\\file.txt".to_string()))
        );
        assert_eq!(Target::parse("./a"), Ok(Target::Local("./a".to_string())));
    }

    #[test]
    fn urls_split_into_parts() {
        let target = remote("sftp://demo@files.example.test:2222/srv/www");
        assert_eq!(target.host, "files.example.test");
        assert_eq!(target.port, 2222);
        assert_eq!(target.username, "demo");
        assert_eq!(target.path, RemotePath::Absolute("/srv/www".to_string()));

        let target = remote("SFTP://demo@files.example.test");
        assert_eq!(target.port, 22);
        assert_eq!(target.path, RemotePath::Home(String::new()));
    }

    #[test]
    fn home_paths_ipv6_and_escapes() {
        assert_eq!(
            remote("sftp://demo@host/~/docs/a%20b.txt").path,
            RemotePath::Home("docs/a b.txt".to_string())
        );
        let target = remote("sftp://me%40work@[::1]:2200/tmp");
        assert_eq!(target.username, "me@work");
        assert_eq!(target.host, "::1");
        assert_eq!(target.port, 2200);
        assert_eq!(remote("sftp://demo@[fe80::1]/").port, 22);
        let error = Target::parse("sftp://demo@host/~/100%.txt").expect_err("accepted");
        assert!(error.contains("write % as %25"));
        assert_eq!(
            remote("sftp://demo@host/~/100%25.txt").path,
            RemotePath::Home("100%.txt".to_string())
        );
    }

    #[test]
    fn ftp_urls_choose_the_protocol_and_default_to_anonymous() {
        let target = remote("ftp://files.example.test/pub");
        assert_eq!(target.protocol, Protocol::Ftp);
        assert_eq!(target.username, ANONYMOUS_USER);
        assert_eq!(target.port, 21);
        let target = remote("ftpes://demo@files.example.test/");
        assert_eq!(target.protocol, Protocol::FtpsExplicit);
        assert_eq!(target.port, 21);
        let target = remote("ftps://demo@files.example.test:2990/");
        assert_eq!(target.protocol, Protocol::FtpsImplicit);
        assert_eq!(target.port, 2990);
        assert_eq!(remote("ftps://demo@files.example.test/").port, 990);
    }

    #[test]
    fn scp_urls_need_a_user_and_use_the_ssh_port() {
        let target = remote("scp://demo@files.example.test/~/a%20b");
        assert_eq!(target.protocol, Protocol::Scp);
        assert_eq!(target.port, 22);
        assert_eq!(target.path, RemotePath::Home("a b".to_string()));
        assert_eq!(remote("SCP://demo@[::1]:2222/srv").port, 2222);
        assert!(Target::parse("scp://files.example.test/srv").is_err());
    }

    #[test]
    fn s3_urls_name_the_bucket_and_key() {
        let target = remote("s3://demo-bucket/backups/a%20b.txt");
        assert_eq!(target.protocol, Protocol::S3);
        assert_eq!(target.host, "demo-bucket");
        assert_eq!(
            target.path,
            RemotePath::Absolute("/backups/a b.txt".to_string())
        );
        assert_eq!(
            remote("S3://demo-bucket").path,
            RemotePath::Absolute("/".to_string())
        );
        for text in ["s3://key@demo-bucket/", "s3:///path", "s3://a b/"] {
            assert!(Target::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn webdav_urls_keep_the_full_server_path() {
        let target = remote("davs://demo@cloud.example.test/remote.php/dav/files/demo/a%20b");
        assert_eq!(target.protocol, Protocol::WebDavs);
        assert_eq!(target.port, 443);
        assert_eq!(
            target.path,
            RemotePath::Absolute("/remote.php/dav/files/demo/a b".to_string())
        );
        let target = remote("dav://demo@[::1]:8080/");
        assert_eq!(target.protocol, Protocol::WebDav);
        assert_eq!((target.host.as_str(), target.port), ("::1", 8080));
        assert_eq!(remote("DAV://demo@host").port, 80);
    }

    #[test]
    fn site_targets_name_a_saved_site() {
        assert_eq!(
            Target::parse("site://Web%20server"),
            Ok(Target::Site(SiteTarget {
                reference: "Web server".to_string(),
                path: None,
            }))
        );
        assert_eq!(
            Target::parse("SITE://Work%2FWeb/var/www"),
            Ok(Target::Site(SiteTarget {
                reference: "Work/Web".to_string(),
                path: Some(RemotePath::Absolute("/var/www".to_string())),
            }))
        );
        assert_eq!(
            Target::parse("site://web/~/logs"),
            Ok(Target::Site(SiteTarget {
                reference: "web".to_string(),
                path: Some(RemotePath::Home("logs".to_string())),
            }))
        );
        assert!(Target::parse("site:///path").is_err());
        assert_eq!(
            RemotePath::from_site("www"),
            RemotePath::Home("www".to_string())
        );
        assert_eq!(
            RemotePath::from_site("/srv"),
            RemotePath::Absolute("/srv".to_string())
        );
    }

    #[test]
    fn invalid_urls_are_rejected() {
        for text in [
            "gopher://demo@host/",
            "sftp://host/path",
            "sftp://@host/",
            "sftp://demo@/x",
            "sftp://demo@host:0/",
            "sftp://demo@host:abc/",
            "sftp://demo@[::1/",
            "sftp://demo@host/%zz",
            "sftp://demo@fe80::1/x",
            "sftp://demo@::1/",
        ] {
            assert!(Target::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn ipv6_addresses_need_brackets() {
        for address in ["fe80::1", "::1", "fe80::1:22", "fe80::"] {
            assert_eq!(
                split_host_port(address, 22),
                Err(INVALID_ADDRESS.to_string()),
                "{address}"
            );
        }
        assert_eq!(
            split_host_port("[fe80::1]:2200", 22),
            Ok(("fe80::1".to_string(), 2200))
        );
        assert_eq!(
            split_host_port("host.test:2200", 22),
            Ok(("host.test".to_string(), 2200))
        );
    }

    #[test]
    fn errors_never_repeat_the_address() {
        for text in [
            "sftp://demo:MARKER@host/x",
            "sftp://demo:MARKER@host:bad/x",
            "sftp://demo:MAR%KER@host/x",
            "sftp://demo:MARKER@/x",
            "sftp://demo:MARKER/rest@host/x",
            "sftp://demo:MARKER@[::1/x",
            "ftp://demo:MARKER/rest@host/x",
            "ftps://demo:@host/MARKER",
            "davs://demo:MARKER@host/x",
            "s3://key:MARKER@demo-bucket/",
            "s3://key:MARKER/rest@demo-bucket/",
            "s3://key:%MARKER/",
            "sftp://demo@host/MARKER%zz",
            "site:///MARKER",
            "site://%MARKER",
            "demo:MARKER@sftp://host/x",
        ] {
            let error = Target::parse(text).expect_err(text);
            assert!(!error.contains("KER"), "{text}");
        }
    }

    #[test]
    fn passwords_in_addresses_are_rejected_and_escaped_colons_are_kept() {
        for scheme in ["sftp", "scp", "ftp", "ftpes", "ftps", "dav", "davs"] {
            let text = format!("{scheme}://demo:MARKER@host/x");
            assert_eq!(Target::parse(&text), Err(PASSWORD_IN_ADDRESS.to_string()));
        }
        assert_eq!(remote("sftp://demo%3Awork@host/x").username, "demo:work");
    }

    #[test]
    fn same_server_ignores_paths_and_host_case() {
        let a = remote("sftp://demo@Host.test/a");
        let b = remote("sftp://demo@host.test/b");
        let c = remote("sftp://other@host.test/b");
        assert!(a.same_server(&b));
        assert!(!a.same_server(&c));
    }
}
