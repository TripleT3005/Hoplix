mod arguments;
mod connection;
mod keys;
mod prompt;
mod renaming;
mod sites;
mod sync;
mod target;
mod transfers;
mod watching;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use hoplix_core::{
    ErrorKind, FileSystem, PROMPT_UNAVAILABLE, PermissionChange, SERVER_CLOSED, Search, SortKey,
    SortOrder, is_safe_name, mode_text, permission_text, remove_recursive, set_permissions_with,
    shown_child, sort_entries,
};

use crate::arguments::{Command, Invocation, USAGE};
use crate::connection::{open, resolve};
use crate::keys::{copy_id, create_key};
use crate::renaming::rename_entries;
use crate::sites::{export_sites, import_sites, load_sites};
use crate::sync::{compare_folders, synchronise, warn_skipped};
use crate::target::Target;
use crate::transfers::transfer;
use crate::watching::watch;

// Constants

const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

// Types

struct Opened {
    file_system: Arc<dyn FileSystem>,
    path: String,
    max_transfers: Option<usize>,
}

// Entry point

fn main() -> ExitCode {
    let invocation = match arguments::parse(std::env::args().skip(1)) {
        Ok(invocation) => invocation,
        Err(message) => {
            eprintln!("{}", arguments::usage_error(&message));
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("hoplix-cli: {error}");
            return ExitCode::from(EXIT_FAILURE);
        }
    };
    match runtime.block_on(run(invocation)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("hoplix-cli: {message}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

// Commands

async fn run(invocation: Invocation) -> Result<(), String> {
    let options = &invocation.options;
    match invocation.command {
        Command::Help => print!("{USAGE}"),
        Command::Version => println!("hoplix-cli {}", env!("CARGO_PKG_VERSION")),
        Command::Sites => {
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
        }
        Command::ExportSites(file) => export_sites(&file, options).await?,
        Command::KeyGen(file) => create_key(&file, options)?,
        Command::CopyId { key, target } => copy_id(&key, &target, options).await?,
        Command::ImportSites(file) => import_sites(&file, options).await?,
        Command::List(target) => {
            let opened = open(&target, options).await?;
            let mut entries = opened
                .file_system
                .list(&opened.path)
                .await
                .map_err(describe)?;
            sort_entries(&mut entries, SortKey::Name, SortOrder::Ascending);
            let file_system = opened.file_system.as_ref();
            entries.retain(|entry| {
                let safe = is_safe_name(&entry.name);
                if !safe {
                    warn_skipped(&shown_child(file_system, &opened.path, &entry.name));
                }
                safe
            });
            for entry in entries {
                let kind = match (entry.is_directory(), entry.is_link) {
                    (true, false) => "d",
                    (true, true) => "D",
                    (false, false) => "-",
                    (false, true) => "l",
                };
                let size = entry.size.map(|size| size.to_string()).unwrap_or_default();
                println!("{kind} {size:>14}  {}", entry.name);
            }
            opened.file_system.close().await;
        }
        Command::Stat(target) => {
            let opened = open(&target, options).await?;
            let properties = opened
                .file_system
                .properties(&opened.path)
                .await
                .map_err(describe)?;
            let entry = &properties.entry;
            println!("path: {}", opened.path);
            println!(
                "type: {}",
                if entry.is_directory() {
                    "directory"
                } else {
                    "file"
                }
            );
            println!("link: {}", if entry.is_link { "yes" } else { "no" });
            if let Some(size) = entry.size {
                println!("size: {size}");
            }
            if let Some(seconds) = entry
                .modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            {
                println!("modified: {} (Unix time)", seconds.as_secs());
            }
            if let Some(mode) = properties.permissions {
                println!(
                    "permissions: {} ({})",
                    mode_text(mode),
                    permission_text(mode)
                );
            }
            if let Some(owner) = &properties.owner {
                println!("owner: {owner}");
            }
            if let Some(group) = &properties.group {
                println!("group: {group}");
            }
            if let Some(attributes) = properties.attributes {
                let flag = |value: bool| if value { "yes" } else { "no" };
                println!("read-only: {}", flag(attributes.read_only));
                println!("hidden: {}", flag(attributes.hidden));
            }
            opened.file_system.close().await;
        }
        Command::Chmod {
            mode,
            target,
            recursive,
        } => {
            let opened = open(&target, options).await?;
            let change = PermissionChange {
                mode,
                recursive,
                files: true,
                folders: true,
            };
            let result =
                set_permissions_with(Arc::clone(&opened.file_system), &opened.path, change).await;
            opened.file_system.close().await;
            let changed = result.map_err(describe)?;
            if recursive {
                println!("{changed} changed");
            }
        }
        Command::Find { target, pattern } => {
            let opened = open(&target, options).await?;
            let mut search = Search::new(
                Arc::clone(&opened.file_system),
                &opened.path,
                &pattern,
                options.depth,
            );
            let mut unreadable = 0;
            while let Some(batch) = search.next_batch().await {
                if let Some(error) = batch.error {
                    unreadable += 1;
                    eprintln!("hoplix-cli: {}", describe(error));
                }
                for hit in batch.hits {
                    let marker = if hit.entry.is_directory() { "/" } else { "" };
                    println!("{}{marker}", hit.path);
                }
            }
            opened.file_system.close().await;
            if unreadable > 0 {
                return Err(format!("{unreadable} folder(s) could not be read"));
            }
        }
        Command::Rename { target, pattern } => {
            let opened = open(&target, options).await?;
            let result = rename_entries(&opened, pattern.unwrap_or_default(), options).await;
            opened.file_system.close().await;
            result?;
        }
        Command::MakeDirectory(target) => {
            let opened = open(&target, options).await?;
            opened
                .file_system
                .create_directory(&opened.path)
                .await
                .map_err(describe)?;
            opened.file_system.close().await;
        }
        Command::Remove { target, recursive } => {
            let opened = open(&target, options).await?;
            let file_system = opened.file_system.as_ref();
            let entry = file_system.metadata(&opened.path).await.map_err(describe)?;
            let result = if entry.is_directory() && !entry.is_link {
                if recursive {
                    remove_recursive(file_system, &opened.path).await
                } else {
                    file_system.remove_directory(&opened.path).await
                }
            } else {
                file_system.remove_file(&opened.path).await
            };
            result.map_err(describe)?;
            file_system.close().await;
        }
        Command::Copy {
            from,
            to,
            recursive,
        } => {
            let source = open(&from, options).await?;
            let target = open(&to, &options.for_second_target()).await?;
            let result = transfer(&source, &target, recursive, options).await;
            source.file_system.close().await;
            target.file_system.close().await;
            result?;
        }
        Command::Compare {
            left,
            right,
            recursive,
        } => {
            let left = open(&left, options).await?;
            let right = open(&right, &options.for_second_target()).await?;
            let result = compare_folders(&left, &right, recursive, options).await;
            left.file_system.close().await;
            right.file_system.close().await;
            result?;
        }
        Command::Sync {
            from,
            to,
            recursive,
        } => {
            if from == to {
                return Err("source and target are the same folder".to_string());
            }
            let source = open(&from, options).await?;
            let target = open(&to, &options.for_second_target()).await?;
            let result = synchronise(&source, &target, recursive, options).await;
            source.file_system.close().await;
            target.file_system.close().await;
            result?;
        }
        Command::Watch {
            local,
            remote,
            recursive,
        } => {
            let target = open(&remote, options).await?;
            let result = watch(&local, &target, recursive, options).await;
            target.file_system.close().await;
            result?;
        }
        Command::Move { from, to } => {
            let same = match (&from, &to) {
                (Target::Local(_), Target::Local(_)) => true,
                (Target::Remote(a), Target::Remote(b)) => a.same_server(b),
                (Target::Site(a), Target::Site(b)) => a.reference == b.reference,
                _ => false,
            };
            if !same {
                return Err("mv only works within the same server".to_string());
            }
            let opened = open(&from, options).await?;
            let destination = match &to {
                Target::Local(path) => path.clone(),
                Target::Remote(remote) => resolve(&opened, &remote.path).await?,
                Target::Site(site) => {
                    let path = site
                        .path
                        .as_ref()
                        .ok_or("mv needs a path in the destination")?;
                    resolve(&opened, path).await?
                }
            };
            opened
                .file_system
                .rename(&opened.path, &destination)
                .await
                .map_err(describe)?;
            opened.file_system.close().await;
        }
    }
    Ok(())
}

// Errors

fn describe(error: hoplix_core::Error) -> String {
    let text = describe_kind(&error);
    match error.hop() {
        Some(hop) if !text.contains(hop) => format!("{text} (at {hop})"),
        _ => text,
    }
}

fn describe_kind(error: &hoplix_core::Error) -> String {
    let detail = error.detail();
    match error.kind() {
        ErrorKind::NotFound => format!("not found: {detail}"),
        ErrorKind::PermissionDenied => format!("permission denied: {detail}"),
        ErrorKind::NotADirectory => format!("not a folder: {detail}"),
        ErrorKind::AlreadyExists => format!("already exists: {detail}"),
        ErrorKind::DirectoryNotEmpty => format!("folder is not empty (use rm -r): {detail}"),
        ErrorKind::ConnectionFailed => match detail.split_once(&format!(": {SERVER_CLOSED}: ")) {
            Some((target, message)) => format!("{target} closed the connection: {message}"),
            None => format!("connection failed: {detail}"),
        },
        ErrorKind::AuthenticationFailed => match detail.strip_suffix(PROMPT_UNAVAILABLE) {
            Some(host) => format!(
                "sign-in failed for {host}the server asks for input such as a one-time code, but stdin is not a terminal. Run hoplix-cli in a terminal to answer"
            ),
            None => format!("sign-in failed for {detail}"),
        },
        ErrorKind::InvalidKey => format!("the key file could not be read: {detail}"),
        ErrorKind::UnknownHostKey => format!("unknown server key: {detail}"),
        ErrorKind::UntrustedCertificate => format!("untrusted certificate: {detail}"),
        ErrorKind::CertificateChanged => format!(
            "WARNING: the server certificate has changed ({detail}) and is not signed by a trusted authority. Someone could be intercepting the connection. Remove the old entry from the trusted certificates file if the change is expected"
        ),
        ErrorKind::HostKeyChanged => format!(
            "WARNING: the server key has changed ({detail}). Someone could be intercepting the connection. Remove the old entry from the known hosts file if the change is expected"
        ),
        ErrorKind::WrongMasterPassword => "the master password is wrong".to_string(),
        ErrorKind::VaultLocked => {
            "the saved passwords are locked: pass --master-password-env <name>".to_string()
        }
        ErrorKind::SecretStorage => format!("the system keyring failed: {detail}"),
        ErrorKind::ChecksumMismatch => {
            format!("the checksum of the copy does not match the original: {detail}")
        }
        ErrorKind::InsufficientStorage => format!(
            "the server refused the file: it is too large or there is not enough space: {detail}"
        ),
        ErrorKind::InvalidName => format!("skipped, the name is not allowed here: {detail}"),
        ErrorKind::Unsupported => format!("not supported here: {detail}"),
        ErrorKind::Other => detail.to_string(),
    }
}

#[cfg(test)]
mod tests;
