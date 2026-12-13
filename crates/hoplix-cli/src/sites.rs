use std::collections::BTreeMap;
use std::path::Path;

use hoplix_core::{
    ConnectionParams, Error, ErrorKind, ExportError, ExportFile, ExportScope, ImportSummary,
    Keyring, Route, SecretBackend, Site, SiteExport, SiteList, Vault, config_dir,
    create_vault_from_keyring, decrypt_export, encrypt_export, is_portable, jump_secret_name,
    proxy_secret_name, secret_name, shown_name, unlock_vault, utc_date,
};

use crate::arguments::Options;
use crate::connection::{chosen_authentication, key_passphrase, route};
use crate::describe;
use crate::target::SiteTarget;

// Sites

pub(crate) fn load_sites() -> Result<SiteList, String> {
    let directory = config_dir().ok_or("no Hoplix configuration folder")?;
    SiteList::load(&directory).map_err(|error| format!("the sites could not be read: {error}"))
}

pub(crate) fn find_site<'a>(sites: &'a SiteList, target: &SiteTarget) -> Result<&'a Site, String> {
    sites.find(&target.reference).map_err(|matches| {
        let reference = shown_name(&target.reference);
        let retired = sites.find_retired(&target.reference);
        if let Some(retired) = retired.filter(|_| matches.is_empty()) {
            format!(
                "the site {} uses {}, which hoplix-cli no longer supports",
                shown_name(&retired.display_path()),
                retired.protocol
            )
        } else if matches.is_empty() {
            format!("no saved site is called {reference} (see hoplix-cli sites)")
        } else {
            let names: Vec<String> = matches
                .iter()
                .map(|site| shown_name(&site.display_path()).into_owned())
                .collect();
            format!(
                "several sites are called {reference}: {}. Use group/name (with %2F) instead",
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
    let chosen = chosen_authentication(options, site.protocol, &site.display_path()).transpose()?;
    let own_passphrase = match chosen {
        Some(_) => None,
        None => key_passphrase(options)?,
    };
    if own_passphrase.is_some() && !site.uses_key_file() {
        return Err(format!(
            "the site {} does not sign in with a key file: --passphrase-env only works with --key or such a site",
            shown_name(&site.display_path())
        ));
    }
    let mut wanted = Vec::new();
    if chosen.is_none() && own_passphrase.is_none() {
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
    if let Some(authentication) = chosen {
        let mut params = site.to_params(None);
        params.authentication = authentication;
        return Ok((params, route));
    }
    if own_passphrase.is_some() {
        return Ok((site.to_params(own_passphrase), route));
    }
    let saved = saved.remove(&secret_name(&site.id));
    if saved.is_none() && !site.uses_key_file() && !site.uses_agent() && !site.is_anonymous() {
        return Err(format!(
            "no password is saved for the site {}: pass --password-env <name>",
            shown_name(&site.name)
        ));
    }
    Ok((site.to_params(saved), route))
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
    for line in site_lines(&sites.sorted()) {
        println!("{line}");
    }
    if !sites.retired.is_empty() {
        eprintln!(
            "{} saved site(s) use S3, which hoplix-cli no longer supports, and are not listed",
            sites.retired.len()
        );
    }
    Ok(())
}

fn site_lines(sites: &[&Site]) -> Vec<String> {
    let names: Vec<String> = sites
        .iter()
        .map(|site| shown_name(&site.display_path()).into_owned())
        .collect();
    let width = names
        .iter()
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0);
    names
        .iter()
        .zip(sites)
        .map(|(name, site)| format!("{name:<width$}  {}", shown_name(&site.address())))
        .collect()
}

pub(crate) async fn export_sites(file: &Path, options: &Options) -> Result<(), String> {
    let sites = load_sites()?;
    let scope = match &options.folder {
        Some(folder) => {
            let folder = hoplix_core::normalize_folder(folder);
            if !sites.all_folders().contains(&folder) {
                return Err(format!(
                    "there is no site group called {}",
                    shown_name(&folder)
                ));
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
    let saved: Vec<String> = sites
        .sites
        .iter()
        .flat_map(Site::saved_secret_names)
        .collect();
    let folder = options
        .folder
        .clone()
        .unwrap_or_else(|| format!("Imported {}", utc_date(std::time::SystemTime::now())));
    let summary = export.import_into(&mut sites, &folder);
    let mut vault = None;
    if !summary.stored.is_empty()
        && SecretBackend::configured(&directory, is_portable()) == SecretBackend::Vault
    {
        vault = Some(vault_for_import(&directory, options, &saved).await?);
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
    println!(
        "{} site(s) imported into {}",
        summary.sites,
        import_place(&summary.folder)
    );
    for warning in import_warnings(&summary) {
        eprintln!("{warning}");
    }
    unsaved_passwords(summary.stored.len(), &failures)
}

fn import_warnings(summary: &ImportSummary) -> Vec<String> {
    let mut warnings = Vec::new();
    if summary.skipped > 0 {
        warnings.push(format!(
            "{} site(s) in the file use S3, which hoplix-cli no longer supports, and were not imported",
            summary.skipped
        ));
    }
    if summary.removed_paths > 0 {
        warnings.push(format!(
            "{} local folder(s) and key file(s) in the file point to a network share, a device or a parent folder and were removed from the imported sites",
            summary.removed_paths
        ));
    }
    warnings
}

fn import_place(folder: &str) -> String {
    if folder.is_empty() {
        "the top level".to_string()
    } else {
        format!("the folder {}", shown_name(folder))
    }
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
    unlock_vault(directory.to_path_buf(), master_password(variable)?)
        .await
        .map_err(describe)
}

/// The vault for imported passwords. In portable mode it is created when missing, because
/// passwords in the keyring would stay on the computer; like the app, creating it moves the
/// passwords of the saved sites from the keyring into it.
async fn vault_for_import(
    directory: &Path,
    options: &Options,
    saved: &[String],
) -> Result<Vault, String> {
    if Vault::exists(directory) {
        return open_vault(directory, options).await;
    }
    let variable = options.master_password_env.as_deref().ok_or(
        "portable Hoplix saves passwords in a file protected by a master password: pass --master-password-env <name> to create it, or set it up in Hoplix under Settings > Saved passwords",
    )?;
    create_vault_from_keyring(
        &Keyring::default(),
        directory.to_path_buf(),
        master_password(variable)?,
        saved,
    )
    .await
    .map(|moved| moved.target)
    .map_err(describe)
}

fn master_password(variable: &str) -> Result<String, String> {
    let password = secret(variable, "master password")?;
    if password.is_empty() {
        return Err("the environment variable for the master password is empty".to_string());
    }
    Ok(password)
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
    use std::path::PathBuf;

    use hoplix_core::Authentication;

    use super::*;
    use crate::arguments::JumpTarget;
    use crate::target::Target;

    const SITES: &str = "[site]
id = key1
name = Keyed
protocol = sftp
host = keyed.example.test
username = demo
auth = key
key_path = id_demo
save_secrets = true
jump_host = hop.example.test
jump_username = hopper
[site]
id = pass1
name = Plain
protocol = sftp
host = plain.example.test
username = demo
auth = password
[site]
id = ftp1
name = Files
protocol = ftp
host = files.example.test
username = demo
auth = password
";

    // The variable only has to exist; PATH does on every platform, and tests cannot set one.
    const VARIABLE: &str = "PATH";

    fn connect(id: &str, options: &Options) -> Result<(ConnectionParams, Route), String> {
        let sites = SiteList::parse(SITES);
        let site = sites.get(id).expect("test site");
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(site_connection(site, options))
    }

    fn variable() -> String {
        std::env::var(VARIABLE).expect("PATH is set")
    }

    #[test]
    fn passphrase_variables_replace_the_saved_passphrase_of_key_sites() {
        let options = Options {
            passphrase_env: Some(VARIABLE.to_string()),
            ..Options::default()
        };
        let (params, route) = connect("key1", &options).expect("connection");
        assert_eq!(
            params.authentication,
            Authentication::KeyFile {
                path: PathBuf::from("id_demo"),
                passphrase: Some(variable()),
            }
        );
        assert_eq!(route.jump_hosts.len(), 1);
        assert_eq!(route.jump_hosts[0].host, "hop.example.test");

        assert_eq!(
            connect("pass1", &options).map(|_| ()),
            Err("the site Plain does not sign in with a key file: --passphrase-env only works with --key or such a site".to_string())
        );
    }

    #[test]
    fn own_sign_ins_and_routes_replace_the_saved_ones() {
        let agent = Options {
            agent: true,
            jump: Some(JumpTarget {
                username: "other".to_string(),
                host: "other-hop.example.test".to_string(),
                port: 22,
            }),
            ..Options::default()
        };
        let (params, route) = connect("key1", &agent).expect("connection");
        assert_eq!(params.authentication, Authentication::Agent);
        assert_eq!(route.jump_hosts.len(), 1);
        assert_eq!(route.jump_hosts[0].host, "other-hop.example.test");
        assert_eq!(
            connect("ftp1", &agent).map(|_| ()),
            Err("--agent only works with SFTP".to_string())
        );

        let key = Options {
            key: Some(PathBuf::from("id_other")),
            passphrase_env: Some(VARIABLE.to_string()),
            ..Options::default()
        };
        let (params, _) = connect("pass1", &key).expect("connection");
        assert_eq!(
            params.authentication,
            Authentication::KeyFile {
                path: PathBuf::from("id_other"),
                passphrase: Some(variable()),
            }
        );

        let password = Options {
            password_env: Some(VARIABLE.to_string()),
            ..Options::default()
        };
        let (params, _) = connect("key1", &password).expect("connection");
        assert_eq!(params.authentication, Authentication::Password(variable()));
    }

    #[test]
    fn retired_sites_are_named_by_name_or_group() {
        let sites = SiteList::parse(
            "[site]
id = s3a
name = Media
folder = Work
protocol = s3
[site]
id = keep1
name = Web
protocol = sftp
host = web.example.test
",
        );
        let retired = "the site Work/Media uses s3, which hoplix-cli no longer supports";
        for address in ["site://Media", "site://Work%2FMedia", "site://s3a/~/docs"] {
            let Ok(Target::Site(target)) = Target::parse(address) else {
                panic!("{address} is no site target");
            };
            assert_eq!(
                find_site(&sites, &target).map(|site| site.id.as_str()),
                Err(retired.to_string()),
                "{address}"
            );
        }
        let Ok(Target::Site(target)) = Target::parse("site://Other%2FMedia") else {
            panic!("no site target");
        };
        assert_eq!(
            find_site(&sites, &target).map(|site| site.id.as_str()),
            Err("no saved site is called Other/Media (see hoplix-cli sites)".to_string())
        );
    }

    #[test]
    fn site_errors_show_imported_names_without_control_characters() {
        let sites = SiteList::parse(
            r"[site]
id = work1
name = Web
folder = Work
protocol = sftp
host = web.example.test
[site]
id = evil1
name = Web
folder = Evil\u{1b}[2J\u{202e}
protocol = sftp
host = evil.example.test
[site]
id = s3a
name = Old\u{1b}]0;title\u{7}
protocol = s3
[site]
id = pass1
name = Plain\u{1b}[2J
protocol = sftp
host = plain.example.test
username = demo
auth = password
",
        );
        assert!(
            sites
                .get("evil1")
                .expect("test site")
                .folder
                .contains('\u{1b}')
        );
        let found = |address: &str| {
            let Ok(Target::Site(target)) = Target::parse(address) else {
                panic!("{address} is no site target");
            };
            find_site(&sites, &target).map(|site| site.id.clone())
        };
        assert_eq!(
            found("site://Web"),
            Err(
                r"several sites are called Web: Work/Web, Evil\u{1b}[2J/Web. Use group/name (with %2F) instead"
                    .to_string()
            )
        );
        assert_eq!(
            found("site://Old%1B%5D0%3Btitle%07"),
            Err(
                r"the site Old\u{1b}]0;title\u{7} uses s3, which hoplix-cli no longer supports"
                    .to_string()
            )
        );
        assert_eq!(
            found("site://Gone%1B%5B2J"),
            Err(r"no saved site is called Gone\u{1b}[2J (see hoplix-cli sites)".to_string())
        );

        let site = sites.get("pass1").expect("test site");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let message = runtime
            .block_on(site_connection(site, &Options::default()))
            .map(|_| ())
            .expect_err("no saved password");
        assert_eq!(
            message,
            r"no password is saved for the site Plain\u{1b}[2J: pass --password-env <name>"
        );
        let passphrase = Options {
            passphrase_env: Some(VARIABLE.to_string()),
            ..Options::default()
        };
        let message = runtime
            .block_on(site_connection(site, &passphrase))
            .map(|_| ())
            .expect_err("no key file");
        assert!(message.starts_with(r"the site Plain\u{1b}[2J does not sign in"));
    }

    #[test]
    fn portable_imports_create_the_vault_with_the_master_password() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-cli-portable-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");

        let message = runtime
            .block_on(vault_for_import(&directory, &Options::default(), &[]))
            .map(|_| ())
            .expect_err("created without a master password");
        assert!(message.contains("--master-password-env"), "{message}");
        assert!(!Vault::exists(&directory));

        let options = Options {
            master_password_env: Some(VARIABLE.to_string()),
            ..Options::default()
        };
        let mut created = runtime
            .block_on(vault_for_import(&directory, &options, &[]))
            .expect("created");
        let secret = variable();
        created.set(&secret_name("abc"), &secret).expect("stored");
        let opened = runtime
            .block_on(vault_for_import(&directory, &options, &[]))
            .expect("opened");
        assert!(
            opened.get(&secret_name("abc")).expect("readable") == Some(secret),
            "the reopened vault lost the secret"
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }

    #[test]
    fn imports_report_skipped_sites_and_removed_paths() {
        let export = SiteExport {
            list: SiteList::parse(
                "[site]
id = s3a
name = Media
protocol = s3
[site]
id = web1
name = Web
protocol = sftp
host = web.example.test
key_path = /dev/zero
local_path = //files.example.test/share
",
            ),
            secrets: BTreeMap::new(),
        };
        let summary = export.import_into(&mut SiteList::default(), "");
        assert_eq!(
            import_warnings(&summary),
            [
                "1 site(s) in the file use S3, which hoplix-cli no longer supports, and were not imported",
                "2 local folder(s) and key file(s) in the file point to a network share, a device or a parent folder and were removed from the imported sites",
            ]
        );
        let plain = SiteExport::default().import_into(&mut SiteList::default(), "");
        assert!(import_warnings(&plain).is_empty());
    }

    #[test]
    fn reports_unsaved_passwords_after_the_import() {
        assert_eq!(unsaved_passwords(3, &[]), Ok(()));
        assert_eq!(
            unsaved_passwords(3, &["keyring locked".to_string(), "other".to_string()]),
            Err("2 of 3 password(s) could not be saved: keyring locked".to_string())
        );
    }

    #[test]
    fn imported_names_are_listed_without_control_characters() {
        let site = |folder: &str, name: &str, host: &str| Site {
            name: name.to_string(),
            folder: folder.to_string(),
            protocol: hoplix_core::Protocol::Sftp,
            host: host.to_string(),
            port: 22,
            ..Site::default()
        };
        let hostile = site("", "evil\u{1b}[2J", "files\u{7}.example.test");
        let plain = site("Work", "Plain", "plain.example.test");
        assert_eq!(
            site_lines(&[&hostile, &plain]),
            [
                r"evil\u{1b}[2J  sftp://files\u{7}.example.test",
                "Work/Plain     sftp://plain.example.test",
            ]
        );
        assert_eq!(
            import_place("Imported\u{9b}2K"),
            r"the folder Imported\u{9b}2K"
        );
        assert_eq!(import_place(""), "the top level");
    }
}
