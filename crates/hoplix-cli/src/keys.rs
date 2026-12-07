use std::path::Path;

use hoplix_core::ErrorKind;
use hoplix_core::{
    AuthorizedKey, KeyInstall, Site, generate_key, install_public_key, public_key_path,
    read_public_key, shown_name,
};

use crate::arguments::{COPY_ID_TARGET, Options};
use crate::connection::open;
use crate::describe;
use crate::sites::{find_site, load_sites, secret};
use crate::target::Target;

// SSH keys

pub(crate) fn create_key(file: &Path, options: &Options) -> Result<(), String> {
    let passphrase = options
        .passphrase_env
        .as_deref()
        .map(new_key_passphrase)
        .transpose()?;
    let comment = options.comment.clone().unwrap_or_else(default_comment);
    let created = generate_key(file, &comment, passphrase.as_deref(), options.overwrite).map_err(
        |error| {
            if error.kind() == ErrorKind::AlreadyExists {
                format!(
                    "{} already exists, pass --overwrite to replace it",
                    shown_name(error.detail())
                )
            } else {
                describe(error)
            }
        },
    )?;
    println!("private key file: {}", created.private_path.display());
    println!("public key file:  {}", created.public_path.display());
    println!("fingerprint:      {}", created.fingerprint);
    println!("{}", created.public_line);
    Ok(())
}

/// An empty variable usually stands for a missing value, such as a secret that a CI job did not
/// get; using it would leave the private key unencrypted against the wish to encrypt it.
fn new_key_passphrase(variable: &str) -> Result<String, String> {
    let passphrase = secret(variable, "key passphrase")?;
    if passphrase.is_empty() {
        return Err(
            "the environment variable for the key passphrase is empty; leave out --passphrase-env to create a key without a passphrase"
                .to_string(),
        );
    }
    Ok(passphrase)
}

fn default_comment() -> String {
    let variable = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    };
    let user = variable(&["USER", "USERNAME"]);
    let host = variable(&["HOSTNAME", "COMPUTERNAME"]);
    match (user, host) {
        (Some(user), Some(host)) => format!("{user}@{}", host.to_lowercase()),
        (Some(user), None) => user,
        _ => String::new(),
    }
}

pub(crate) fn authorized_entry(file: &Path) -> Result<AuthorizedKey, String> {
    match read_public_key(file) {
        Ok(entry) => Ok(entry),
        Err(error) => {
            let public = public_key_path(file);
            if public.is_file() {
                read_public_key(&public).map_err(describe)
            } else {
                Err(describe(error))
            }
        }
    }
}

pub(crate) async fn copy_id(file: &Path, target: &Target, options: &Options) -> Result<(), String> {
    let entry = authorized_entry(file)?;
    if let Target::Site(reference) = target {
        let sites = load_sites()?;
        ssh_site(find_site(&sites, reference)?)?;
    }
    let opened = open(target, options).await?;
    let label = shown_name(&opened.file_system.label().unwrap_or_default()).into_owned();
    let result = install_public_key(opened.file_system.as_ref(), &entry).await;
    opened.file_system.close().await;
    match result.map_err(describe)? {
        KeyInstall::Added => println!(
            "added {} to ~/.ssh/authorized_keys on {label}",
            entry.fingerprint
        ),
        KeyInstall::AlreadyPresent => println!(
            "{} is already in ~/.ssh/authorized_keys on {label}, nothing changed",
            entry.fingerprint
        ),
    }
    Ok(())
}

pub(crate) fn ssh_site(site: &Site) -> Result<(), String> {
    if site.protocol.uses_ssh() {
        Ok(())
    } else {
        Err(COPY_ID_TARGET.to_string())
    }
}
