use std::sync::Arc;

use crate::connection::{
    Authentication, ConnectionParams, HostKeyApprover, HostKeyTrust, Protocol,
};
use crate::keyboard_interactive::SharedPrompter;
use crate::proxy::Proxy;
use crate::scp::ScpFileSystem;
use crate::{
    ConnectionOptions, Error, ErrorKind, FileSystem, FtpFileSystem, Result, S3FileSystem,
    SftpFileSystem, TrustStore, WebDavFileSystem,
};

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpHost {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub authentication: Authentication,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relay {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub authentication: Authentication,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Route {
    pub proxy: Option<Proxy>,
    pub jump_hosts: Vec<JumpHost>,
    pub relay: Option<Relay>,
}

// Jump hosts

impl JumpHost {
    pub const DEFAULT_PORT: u16 = 22;

    pub fn label(&self) -> String {
        ssh_label(&self.username, &self.host, self.port)
    }
}

// Relays

impl Relay {
    pub fn label(&self) -> String {
        ssh_label(&self.username, &self.host, self.port)
    }

    pub fn login(&self, target: &ConnectionParams) -> String {
        format!(
            "{},{}",
            self.username,
            ssh_label(&target.username, &target.host, target.port)
        )
    }
}

fn ssh_label(username: &str, host: &str, port: u16) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    if port == JumpHost::DEFAULT_PORT {
        format!("{username}@{host}")
    } else {
        format!("{username}@{host}:{port}")
    }
}

// Routes

impl Route {
    pub const SSH_ONLY: &str = "jump hosts and SSH relays only work with SFTP and SCP";

    pub fn is_direct(&self) -> bool {
        self.proxy.is_none() && !self.uses_ssh()
    }

    pub fn uses_ssh(&self) -> bool {
        !self.jump_hosts.is_empty() || self.relay.is_some()
    }
}

// Connecting

pub async fn connect_via(
    params: &ConnectionParams,
    route: &Route,
    trust_store: &TrustStore,
    trusted: &[HostKeyTrust],
) -> Result<Arc<dyn FileSystem>> {
    connect_via_with(
        params,
        route,
        &ConnectionOptions::default(),
        trust_store,
        trusted,
    )
    .await
}

pub async fn connect_via_with(
    params: &ConnectionParams,
    route: &Route,
    options: &ConnectionOptions,
    trust_store: &TrustStore,
    trusted: &[HostKeyTrust],
) -> Result<Arc<dyn FileSystem>> {
    connect_via_prompting(params, route, options, trust_store, trusted, None).await
}

pub async fn connect_via_prompting(
    params: &ConnectionParams,
    route: &Route,
    options: &ConnectionOptions,
    trust_store: &TrustStore,
    trusted: &[HostKeyTrust],
    prompter: Option<SharedPrompter>,
) -> Result<Arc<dyn FileSystem>> {
    connect_via_approving(params, route, options, trust_store, trusted, prompter, None).await
}

pub async fn connect_via_approving(
    params: &ConnectionParams,
    route: &Route,
    options: &ConnectionOptions,
    trust_store: &TrustStore,
    trusted: &[HostKeyTrust],
    prompter: Option<SharedPrompter>,
    approver: Option<HostKeyApprover>,
) -> Result<Arc<dyn FileSystem>> {
    match params.protocol {
        Protocol::Sftp => {
            let file_system = SftpFileSystem::connect_prompting(
                params,
                route,
                options,
                &trust_store.known_hosts,
                trusted,
                prompter,
                approver,
            )
            .await?;
            Ok(Arc::new(file_system))
        }
        Protocol::Scp => {
            let file_system = ScpFileSystem::connect_prompting(
                params,
                route,
                options,
                &trust_store.known_hosts,
                trusted,
                prompter,
                approver,
            )
            .await?;
            Ok(Arc::new(file_system))
        }
        Protocol::Ftp | Protocol::FtpsExplicit | Protocol::FtpsImplicit => {
            if route.uses_ssh() {
                return Err(Error::new(ErrorKind::Other, Route::SSH_ONLY));
            }
            let file_system = FtpFileSystem::connect_via_with(
                params,
                route.proxy.as_ref(),
                options,
                &trust_store.certificates,
                trusted
                    .iter()
                    .rev()
                    .find(|trust| trust.address.is(&params.host, params.port))
                    .cloned(),
            )
            .await?;
            Ok(Arc::new(file_system))
        }
        Protocol::WebDav | Protocol::WebDavs => {
            if route.uses_ssh() {
                return Err(Error::new(ErrorKind::Other, Route::SSH_ONLY));
            }
            let file_system = WebDavFileSystem::connect(
                params,
                route.proxy.as_ref(),
                options,
                &trust_store.certificates,
                trusted
                    .iter()
                    .rev()
                    .find(|trust| trust.address.is(&params.host, params.port))
                    .cloned(),
            )
            .await?;
            Ok(Arc::new(file_system))
        }
        Protocol::S3 => {
            if route.uses_ssh() {
                return Err(Error::new(ErrorKind::Other, Route::SSH_ONLY));
            }
            let host = if params.host.trim().is_empty() {
                options.s3.default_endpoint()
            } else {
                params.host.clone()
            };
            let file_system = S3FileSystem::connect(
                params,
                route.proxy.as_ref(),
                options,
                &trust_store.certificates,
                s3_trust(trusted, &host, params.port),
            )
            .await?;
            Ok(Arc::new(file_system))
        }
    }
}

// S3 trust

// A certificate accepted for a bucket in virtual-host style (`bucket.endpoint`) also applies to
// the endpoint itself, so subdomains of the endpoint match as well.
fn s3_trust(trusted: &[HostKeyTrust], host: &str, port: u16) -> Option<HostKeyTrust> {
    trusted
        .iter()
        .rev()
        .find(|trust| {
            let candidate = trust.address.host.to_ascii_lowercase();
            let host = host.to_ascii_lowercase();
            trust.address.port == port
                && (candidate == host
                    || candidate
                        .strip_suffix(&host)
                        .is_some_and(|prefix| prefix.ends_with('.')))
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::HostAddress;
    use crate::proxy::{ProxyCredentials, ProxyKind};
    use crate::test_support::test_password;

    fn jump(port: u16, authentication: Authentication) -> JumpHost {
        JumpHost {
            host: "bastion.test".to_string(),
            port,
            username: "hop".to_string(),
            authentication,
        }
    }

    #[test]
    fn s3_trust_takes_the_newest_entry_for_the_endpoint_and_its_buckets() {
        let trust = |host: &str, port, fingerprint: &str| HostKeyTrust {
            address: HostAddress::new(host, port),
            fingerprint: fingerprint.to_string(),
            remember: true,
        };
        let trusted = [
            trust("s3.example.test", 443, "endpoint"),
            trust("bucket.s3.example.test", 443, "bucket"),
            trust("other.test", 443, "other"),
            trust("evil-s3.example.test", 443, "lookalike"),
            trust("s3.example.test", 9000, "other port"),
        ];

        let found = |host, port| s3_trust(&trusted, host, port).map(|trust| trust.fingerprint);

        assert_eq!(found("s3.example.test", 443).as_deref(), Some("bucket"));
        assert_eq!(
            found("S3.Example.Test", 9000).as_deref(),
            Some("other port")
        );
        assert_eq!(found("example.test", 443).as_deref(), Some("lookalike"));
        assert_eq!(
            found("bucket.s3.example.test", 443).as_deref(),
            Some("bucket")
        );
        assert_eq!(found("s3.example.test", 8443), None);
        assert_eq!(found("missing.test", 443), None);
    }

    #[test]
    fn jump_host_labels_hide_the_default_port() {
        assert_eq!(jump(22, Authentication::Agent).label(), "hop@bastion.test");
        assert_eq!(
            jump(2222, Authentication::Agent).label(),
            "hop@bastion.test:2222"
        );
        let mut ipv6 = jump(22, Authentication::Agent);
        ipv6.host = "fe80::1".to_string();
        assert_eq!(ipv6.label(), "hop@[fe80::1]");
    }

    #[test]
    fn routes_hide_all_secrets_in_debug_output() {
        let jump_password = test_password();
        let proxy_password = test_password();
        let route = Route {
            proxy: Some(Proxy {
                kind: ProxyKind::Http,
                host: "proxy.test".to_string(),
                port: 3128,
                credentials: Some(ProxyCredentials {
                    username: "user".to_string(),
                    password: proxy_password.clone(),
                }),
            }),
            jump_hosts: vec![jump(22, Authentication::Password(jump_password.clone()))],
            relay: None,
        };
        let output = format!("{route:?}");
        assert!(!output.contains(&jump_password));
        assert!(!output.contains(&proxy_password));
        assert!(output.contains("bastion.test") && output.contains("proxy.test"));
        assert!(!route.is_direct());
        assert!(Route::default().is_direct());
    }

    #[tokio::test]
    async fn ftp_refuses_jump_hosts() {
        let params = ConnectionParams {
            protocol: Protocol::Ftp,
            host: "127.0.0.1".to_string(),
            port: 9,
            username: "demo".to_string(),
            authentication: Authentication::Password(test_password()),
        };
        let route = Route {
            proxy: None,
            jump_hosts: vec![jump(22, Authentication::Agent)],
            relay: None,
        };
        let directory = std::env::temp_dir();
        let trust_store = TrustStore {
            known_hosts: directory.join("hoplix-route-known-hosts"),
            certificates: directory.join("hoplix-route-certificates"),
        };
        let error = connect_via(&params, &route, &trust_store, &[])
            .await
            .expect_err("refused");
        assert_eq!(error.detail(), Route::SSH_ONLY);

        let route = Route {
            relay: Some(relay(22)),
            ..Route::default()
        };
        assert!(!route.is_direct());
        let error = connect_via(&params, &route, &trust_store, &[])
            .await
            .expect_err("refused");
        assert_eq!(error.detail(), Route::SSH_ONLY);
    }

    fn relay(port: u16) -> Relay {
        Relay {
            host: "relay.test".to_string(),
            port,
            username: "gate".to_string(),
            authentication: Authentication::Password(test_password()),
        }
    }

    #[test]
    fn relays_log_in_with_the_target_in_the_user_name() {
        let mut target = ConnectionParams {
            protocol: Protocol::Sftp,
            host: "files.test".to_string(),
            port: 22,
            username: "demo".to_string(),
            authentication: Authentication::Password(test_password()),
        };
        assert_eq!(relay(22).login(&target), "gate,demo@files.test");
        assert_eq!(relay(2200).label(), "gate@relay.test:2200");
        target.port = 2222;
        assert_eq!(relay(22).login(&target), "gate,demo@files.test:2222");
        target.host = "fe80::1".to_string();
        assert_eq!(relay(22).login(&target), "gate,demo@[fe80::1]:2222");
        let output = format!("{:?}", relay(22));
        assert!(output.contains("Password(***)"));
    }
}
