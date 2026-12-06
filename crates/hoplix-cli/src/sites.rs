use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hoplix_core::{
    Authentication, ConnectionParams, Error, ErrorKind, ExportError, ExportFile, ExportScope,
    Keyring, Route, SecretBackend, Site, SiteExport, SiteList, Vault, config_dir, decrypt_export,
    encrypt_export, jump_secret_name, proxy_secret_name, secret_name, unlock_vault, utc_date,
};

use crate::arguments::Options;
use crate::connection::route;
use crate::describe;
use crate::target::SiteTarget;

// Sites

pub(crate) fn load_sites() -> Result<SiteList, String> {
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    SiteList::load(&directory).map_err(|error| format!("the sites could not be read: {error}"))
}

pub(crate) fn find_site<'a>(sites: &'a SiteList, target: &SiteTarget) -> Result<&'a Site, String> {
    sites.find(&target.reference).map_err(|matches| {
        let reference = target.reference.trim();
        let retired = sites.retired.iter().find(|retired| {
            retired.id == reference || retired.name.eq_ignore_ascii_case(reference)
        });
        if let Some(retired) = retired.filter(|_| matches.is_empty()) {
            format!(
                "the site {} uses {}, which hoplix-cli no longer supports",
                retired.name, retired.protocol
            )
        } else if matches.is_empty() {
            format!(
                "no saved site is called {} (see hoplix-cli sites)",
                target.reference
            )
        } else {
            let names: Vec<String> = matches.iter().map(|site| site.display_path()).collect();
            format!(
                "several sites are called {}: {}. Use group/name (with %2F) instead",
                target.reference,
                names.join(", ")
            )
        }
    })
}

pub(crate) async fn site_connection(
    site: &Site,
    options: &Options,
) -> Result<(ConnectionParams, Route), String> {
    let own_route = options.jump.is_some() || options.proxy.is_some();
    let password_env = options.password_env.as_deref();
    let own_sign_in = options.agent || options.key.is_some() || password_env.is_some();
    let mut wanted = Vec::new();
    if !own_sign_in {
        wanted.push(secret_name(&site.id));
    }
    if !own_route {
        wanted.push(jump_secret_name(&site.id, 0));
        wanted.push(proxy_secret_name(&site.id));
    }
    let names: Vec<String> = site
        .saved_secret_names()
        .into_iter()
        .filter(|name| wanted.contains(name))
        .collect();
    let mut saved = saved_secrets(&names, options).await?;
    let route = if own_route {
        route(options)?
    } else {
        site.route(
            saved.remove(&jump_secret_name(&site.id, 0)),
            saved.remove(&proxy_secret_name(&site.id)),
        )
    };
    let mut params = site.to_params(None);
    if options.agent {
        params.authentication = Authentication::Agent;
        return Ok((params, route));
    }
    if let Some(key) = &options.key {
        let passphrase = options
            .passphrase_env
            .as_deref()
            .map(|name| secret(name, "key passphrase"))
            .transpose()?;
        params.authentication = Authentication::KeyFile {
            path: PathBuf::from(key),
            passphrase,
        };
        return Ok((params, route));
    }
    if let Some(name) = password_env {
        params.authentication = Authentication::Password(secret(
            name,
            &format!("password of {}", site.display_path()),
        )?);
        return Ok((params, route));
    }
    let saved = saved.remove(&secret_name(&site.id));
    if saved.is_none() && !site.uses_key_file() && !site.uses_agent() && !site.is_anonymous() {
        return Err(format!(
            "no password is saved for the site {}: pass --password-env <name>",
            site.name
        ));
    }
    let params = site.to_params(saved);
    Ok((params, route))
}

async fn saved_secrets(
    names: &[String],
    options: &Options,
) -> Result<BTreeMap<String, String>, String> {
    let mut secrets = BTreeMap::new();
    if names.is_empty() {
        return Ok(secrets);
    }
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    let vault = match SecretBackend::detect(&directory) {
        SecretBackend::Vault => Some(open_vault(&directory, options).await?),
        SecretBackend::Keyring => None,
    };
    let keyring = Keyring::default();
    for name in names {
        let value = match &vault {
            Some(vault) => vault.get(name).map_err(describe)?,
            None => keyring.get(name).await.map_err(describe)?,
        };
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            secrets.insert(name.clone(), value);
        }
    }
    Ok(secrets)
}

// Site lists

pub(crate) fn print_sites() -> Result<(), String> {
    let sites = load_sites()?;
    let sorted = sites.sorted();
    let width = sorted
        .iter()
        .map(|site| site.display_path().chars().count())
        .max()
        .unwrap_or(0);
    for site in sorted {
        println!("{:<width$}  {}", site.display_path(), site.address());
    }
    if !sites.retired.is_empty() {
        eprintln!(
            "{} saved site(s) use S3, which hoplix-cli no longer supports, and are not listed",
            sites.retired.len()
        );
    }
    Ok(())
}

pub(crate) async fn export_sites(file: &Path, options: &Options) -> Result<(), String> {
    let sites = load_sites()?;
    let scope = match &options.folder {
        Some(folder) => {
            let folder = hoplix_core::normalize_folder(folder);
            if !sites.all_folders().contains(&folder) {
                return Err(format!("there is no site group called {folder}"));
            }
            ExportScope::Folder(folder)
        }
        None => ExportScope::All,
    };
    let list = SiteExport::select(&sites, &scope);
    let mut export = SiteExport {
        list,
        secrets: BTreeMap::new(),
    };
    let text = if options.include_passwords {
        let password = options
            .password_env
            .as_deref()
            .map(|name| secret(name, "export password"))
            .transpose()?
            .unwrap_or_default();
        export.secrets = read_secrets(&export.list, options).await?;
        encrypt_export(export.clone(), password)
            .await
            .map_err(describe_export)?
    } else {
        export.to_plain_text()
    };
    hoplix_core::write_atomically(file, text.as_bytes())
        .map_err(|error| format!("{}: {error}", file.display()))?;
    println!(
        "{} site(s) exported to {}",
        export.site_count(),
        file.display()
    );
    Ok(())
}

pub(crate) async fn import_sites(file: &Path, options: &Options) -> Result<(), String> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let export = match ExportFile::parse(&text).map_err(describe_export)? {
        ExportFile::Plain(export) => export,
        ExportFile::Encrypted(sealed) => {
            let variable = options.password_env.as_deref().ok_or(
                "the site list is encrypted: pass its password with --password-env <name>",
            )?;
            decrypt_export(sealed, secret(variable, "export password")?)
                .await
                .map_err(describe_export)?
        }
    };
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    let mut sites = load_sites()?;
    let folder = options
        .folder
        .clone()
        .unwrap_or_else(|| format!("Imported {}", utc_date(std::time::SystemTime::now())));
    let summary = export.import_into(&mut sites, &folder);
    let mut vault = None;
    if !summary.stored.is_empty() && SecretBackend::detect(&directory) == SecretBackend::Vault {
        vault = Some(open_vault(&directory, options).await?);
    }
    sites
        .save(&directory)
        .map_err(|error| format!("the sites could not be saved: {error}"))?;
    let mut failures = Vec::new();
    for (name, value) in &summary.stored {
        let stored = match &mut vault {
            Some(vault) => vault.set(name, value),
            None => Keyring::default().set(name, value).await,
        };
        if let Err(error) = stored {
            failures.push(describe(error));
        }
    }
    let place = if summary.folder.is_empty() {
        "the top level".to_string()
    } else {
        format!("the folder {}", summary.folder)
    };
    println!("{} site(s) imported into {place}", summary.sites);
    if summary.skipped > 0 {
        eprintln!(
            "{} site(s) in the file use S3, which hoplix-cli no longer supports, and were not imported",
            summary.skipped
        );
    }
    unsaved_passwords(summary.stored.len(), &failures)
}

fn unsaved_passwords(total: usize, failures: &[String]) -> Result<(), String> {
    match failures.first() {
        None => Ok(()),
        Some(first) => Err(format!(
            "{} of {total} password(s) could not be saved: {first}",
            failures.len()
        )),
    }
}

async fn read_secrets(
    list: &SiteList,
    options: &Options,
) -> Result<BTreeMap<String, String>, String> {
    let names: Vec<String> = list
        .sites
        .iter()
        .flat_map(Site::saved_secret_names)
        .collect();
    saved_secrets(&names, options).await
}

async fn open_vault(directory: &Path, options: &Options) -> Result<Vault, String> {
    let variable = options
        .master_password_env
        .as_deref()
        .ok_or_else(|| describe(Error::new(ErrorKind::VaultLocked, "")))?;
    unlock_vault(
        directory.to_path_buf(),
        secret(variable, "master password")?,
    )
    .await
    .map_err(describe)
}

fn describe_export(error: ExportError) -> String {
    match error {
        ExportError::NotASiteList => "the file is not a Hoplix site list".to_string(),
        ExportError::NewerVersion => {
            "the site list was made by a newer Hoplix version; update Hoplix first".to_string()
        }
        ExportError::WrongPassword => "the password of the site list is wrong".to_string(),
        ExportError::Damaged => "the site list is damaged or was changed".to_string(),
        ExportError::EmptyPassword => "the export password must not be empty".to_string(),
        ExportError::Encryption => "the site list could not be encrypted".to_string(),
        ExportError::TooManyIterations => {
            "the site list asks for an unusually slow key derivation and was not opened".to_string()
        }
    }
}

pub(crate) fn secret(name: &str, purpose: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| {
        format!(
            "the environment variable for the {purpose} is not set (options ending in -env take its name, not the value)"
        )
    })
}

// Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_unsaved_passwords_after_the_import() {
        assert_eq!(unsaved_passwords(3, &[]), Ok(()));
        assert_eq!(
            unsaved_passwords(3, &["keyring locked".to_string(), "other".to_string()]),
            Err("2 of 3 password(s) could not be saved: keyring locked".to_string())
        );
    }
}
