use std::sync::{Arc, Mutex};

use hoplix_core::{
    ANONYMOUS_USER, Authentication, ConnectionOptions, ConnectionParams, Error, ErrorKind,
    FileSystem, HostKeyApprover, HostKeyTrust, JumpHost, LocalFileSystem, Protocol,
    ProxyCredentials, Relay, Route, SharedPrompter, TrustStore, shown_name,
};

use crate::arguments::Options;
use crate::sites::{find_site, load_sites, secret, site_connection};
use crate::target::{RemotePath, RemoteTarget, Target};
use crate::{Opened, describe};

// Connecting

pub(crate) async fn open(target: &Target, options: &Options) -> Result<Opened, String> {
    match target {
        Target::Local(path) => Ok(Opened {
            file_system: Arc::new(LocalFileSystem),
            path: path.clone(),
            max_transfers: None,
        }),
        Target::Remote(remote) => {
            let params = ConnectionParams {
                protocol: remote.protocol,
                host: remote.host.clone(),
                port: remote.port,
                username: remote.username.clone(),
                authentication: authentication(remote, options)?,
            };
            let route = route(options)?;
            let file_system =
                connect(&params, &route, &ConnectionOptions::default(), options).await?;
            let path = locate(file_system.as_ref(), &remote.path).await?;
            Ok(Opened {
                file_system,
                path,
                max_transfers: None,
            })
        }
        Target::Site(target) => {
            let sites = load_sites()?;
            let site = find_site(&sites, target)?;
            let (params, route) = site_connection(site, options).await?;
            let file_system = connect(&params, &route, &site.options, options).await?;
            let path = target
                .path
                .clone()
                .unwrap_or_else(|| RemotePath::from_site(&site.remote_path));
            let path = locate(file_system.as_ref(), &path).await?;
            Ok(Opened {
                file_system,
                path,
                max_transfers: site.max_transfers,
            })
        }
    }
}

async fn locate(file_system: &dyn FileSystem, path: &RemotePath) -> Result<String, String> {
    match path {
        RemotePath::Absolute(path) => Ok(path.clone()),
        RemotePath::Home(relative) => {
            let home = file_system.home().await.map_err(describe)?;
            Ok(if relative.is_empty() {
                home
            } else {
                file_system.join(&home, relative)
            })
        }
    }
}

pub(crate) async fn resolve(opened: &Opened, path: &RemotePath) -> Result<String, String> {
    locate(opened.file_system.as_ref(), path).await
}

async fn connect(
    params: &ConnectionParams,
    route: &Route,
    connection: &ConnectionOptions,
    options: &Options,
) -> Result<Arc<dyn FileSystem>, String> {
    let mut trust_store = TrustStore::default_location().ok_or("no folder for the trust files")?;
    if let Some(path) = &options.known_hosts {
        trust_store.known_hosts.clone_from(path);
    }
    if let Some(path) = &options.trusted_certificates {
        trust_store.certificates.clone_from(path);
    }
    let hops = route.jump_hosts.len() + 1;
    let prompter = crate::prompt::is_available()
        .then(|| Arc::new(crate::prompt::TerminalPrompter) as SharedPrompter);
    let trusted: Arc<Mutex<Vec<HostKeyTrust>>> = Arc::default();
    let approver = host_key_approver(Arc::clone(&trusted), hops, &params.host, options);
    loop {
        let known = trusted.lock().map(|list| list.clone()).unwrap_or_default();
        let error = match hoplix_core::connect_via_approving(
            params,
            route,
            connection,
            &trust_store,
            &known,
            prompter.clone(),
            Some(Arc::clone(&approver)),
        )
        .await
        {
            Ok(file_system) => return Ok(file_system),
            Err(error) => error,
        };
        if let Some(message) = refused_anonymous(params, &error) {
            return Err(message);
        }
        let mut list = trusted.lock().map_err(|error| error.to_string())?;
        let (trust, notice) = next_trust(error, &list, hops, &params.host, options)?;
        eprintln!("{notice}");
        list.push(trust);
    }
}

pub(crate) fn host_key_approver(
    trusted: Arc<Mutex<Vec<HostKeyTrust>>>,
    hops: usize,
    target: &str,
    options: &Options,
) -> HostKeyApprover {
    let target = target.to_string();
    let options = options.clone();
    Arc::new(move |error: &Error| {
        let mut list = trusted.lock().ok()?;
        let (trust, notice) = next_trust(error.clone(), &list, hops, &target, &options).ok()?;
        eprintln!("{notice}");
        list.push(trust.clone());
        Some(trust)
    })
}

pub(crate) fn refused_anonymous(params: &ConnectionParams, error: &Error) -> Option<String> {
    let label = params.label();
    let refused = params.is_anonymous()
        && error.kind() == ErrorKind::AuthenticationFailed
        && error.hop().is_none()
        && error.detail() == label;
    refused.then(|| {
        let target = label
            .strip_prefix(&format!("{ANONYMOUS_USER}@"))
            .unwrap_or(&label);
        format!(
            "the server {} refused the anonymous sign-in; it probably does not allow it. Sign in with a user name and password, for example {} with --password-env <name>",
            shown_name(target),
            shown_name(&params.url("/").replacen("://", "://<user>@", 1))
        )
    })
}

pub(crate) fn next_trust(
    error: Error,
    trusted: &[HostKeyTrust],
    hops: usize,
    target: &str,
    options: &Options,
) -> Result<(HostKeyTrust, String), String> {
    let trust = HostKeyTrust::for_error(&error, options.remember_host_key)
        .filter(|_| trusted.len() < hops && !trusted.iter().any(|trust| trust.answers(&error)));
    let Some(trust) = trust else {
        return Err(describe(error));
    };
    let what = if error.kind() == ErrorKind::UnknownHostKey {
        "server key"
    } else {
        "certificate"
    };
    let host = shown_name(error.hop().unwrap_or(target));
    let fingerprint = &trust.fingerprint;
    if !options.accept_host_key && !options.remember_host_key {
        return Err(format!(
            "the {what} of {host} is not trusted ({fingerprint}). Check it and run again with --accept-host-key or --remember-host-key"
        ));
    }
    let notice = format!("Trusting {what} {fingerprint} of {host}");
    Ok((trust, notice))
}

pub(crate) fn route(options: &Options) -> Result<Route, String> {
    let proxy = match &options.proxy {
        Some(proxy) => {
            let mut proxy = proxy.clone();
            if let (Some(username), Some(variable)) =
                (&options.proxy_user, &options.proxy_password_env)
            {
                proxy.credentials = Some(ProxyCredentials {
                    username: username.clone(),
                    password: secret(variable, "proxy password")?,
                });
            }
            Some(proxy)
        }
        None => None,
    };
    let mut route = Route {
        proxy,
        ..Route::default()
    };
    if let Some(jump) = &options.jump {
        let authentication = jump_authentication(options)?;
        if options.jump_relay {
            route.relay = Some(Relay {
                host: jump.host.clone(),
                port: jump.port,
                username: jump.username.clone(),
                authentication,
            });
        } else {
            route.jump_hosts.push(JumpHost {
                host: jump.host.clone(),
                port: jump.port,
                username: jump.username.clone(),
                authentication,
            });
        }
    }
    Ok(route)
}

fn jump_authentication(options: &Options) -> Result<Authentication, String> {
    if let Some(key) = &options.jump_key {
        let passphrase = options
            .jump_passphrase_env
            .as_deref()
            .map(|name| secret(name, "passphrase of the jump host key"))
            .transpose()?;
        return Ok(Authentication::KeyFile {
            path: key.clone(),
            passphrase,
        });
    }
    match &options.jump_password_env {
        Some(name) => Ok(Authentication::Password(secret(
            name,
            "password of the jump host",
        )?)),
        None => Ok(Authentication::Agent),
    }
}

pub(crate) fn authentication(
    remote: &RemoteTarget,
    options: &Options,
) -> Result<Authentication, String> {
    if let Some(chosen) = chosen_authentication(options, remote.protocol, &remote.host) {
        return chosen;
    }
    if remote.username == ANONYMOUS_USER && !remote.protocol.supports_key_files() {
        return Ok(Authentication::anonymous());
    }
    if remote.protocol.uses_ssh() && crate::prompt::is_available() {
        return Ok(Authentication::Password(String::new()));
    }
    Err(
        "sign in needs --key <file>, --agent or --password-env <name> (or a terminal that answers the server's prompts)"
            .to_string(),
    )
}

pub(crate) fn chosen_authentication(
    options: &Options,
    protocol: Protocol,
    label: &str,
) -> Option<Result<Authentication, String>> {
    if options.agent {
        if !protocol.supports_key_files() {
            return Some(Err("--agent only works with SFTP".to_string()));
        }
        return Some(Ok(Authentication::Agent));
    }
    if let Some(key) = &options.key {
        return Some(
            key_passphrase(options).map(|passphrase| Authentication::KeyFile {
                path: key.clone(),
                passphrase,
            }),
        );
    }
    options.password_env.as_deref().map(|name| {
        secret(name, &format!("password of {}", shown_name(label))).map(Authentication::Password)
    })
}

pub(crate) fn key_passphrase(options: &Options) -> Result<Option<String>, String> {
    options
        .passphrase_env
        .as_deref()
        .map(|name| secret(name, "key passphrase"))
        .transpose()
}
