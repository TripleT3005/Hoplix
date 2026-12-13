mod arguments;
mod connection;
mod files;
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

use hoplix_core::{ErrorKind, FileSystem, PROMPT_UNAVAILABLE, Reason, SERVER_CLOSED, shown_name};

use crate::arguments::{Command, Invocation, USAGE};
use crate::connection::open;
use crate::files::{
    change_permissions, find, list, make_directory, move_entry, remove, show_properties,
};
use crate::keys::{copy_id, create_key};
use crate::renaming::rename_entries;
use crate::sites::{export_sites, import_sites, print_sites};
use crate::sync::{compare_folders, synchronise};
use crate::transfers::transfer;
use crate::watching::{check_local_folder, watch};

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
    restrict_dll_search();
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
        Command::Sites => print_sites()?,
        Command::ExportSites(file) => export_sites(&file, options).await?,
        Command::KeyGen(file) => create_key(&file, options)?,
        Command::CopyId { key, target } => copy_id(&key, &target, options).await?,
        Command::ImportSites(file) => import_sites(&file, options).await?,
        Command::List(target) => list(&target, options).await?,
        Command::Stat(target) => show_properties(&target, options).await?,
        Command::Chmod {
            mode,
            target,
            recursive,
        } => change_permissions(&target, mode, recursive, options).await?,
        Command::Find { target, pattern } => find(&target, &pattern, options).await?,
        Command::Rename { target, pattern } => {
            let opened = open(&target, options).await?;
            let result = rename_entries(&opened, pattern.unwrap_or_default(), options).await;
            opened.file_system.close().await;
            result?;
        }
        Command::MakeDirectory(target) => make_directory(&target, options).await?,
        Command::Remove { target, recursive } => remove(&target, recursive, options).await?,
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
            // Checked before connecting, so a typo does not first ask for a password or code.
            check_local_folder(&local)?;
            let target = open(&remote, options).await?;
            let result = watch(&local, &target, recursive, options).await;
            target.file_system.close().await;
            result?;
        }
        Command::Move { from, to } => move_entry(&from, &to, options).await?,
    }
    Ok(())
}

// Errors

fn describe(error: hoplix_core::Error) -> String {
    let text = describe_kind(&error);
    match error.hop().map(shown_name) {
        Some(hop) if !text.contains(hop.as_ref()) => format!("{text} (at {hop})"),
        _ => text,
    }
}

fn describe_kind(error: &hoplix_core::Error) -> String {
    if let Some(text) = describe_reason(error) {
        return text;
    }
    let detail = shown_name(error.detail());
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
        ErrorKind::InsufficientStorage => {
            format!("the file does not fit: it is too large or there is not enough space: {detail}")
        }
        ErrorKind::InvalidName => format!("skipped, the name is not allowed here: {detail}"),
        ErrorKind::SameFile => format!("source and target are the same file: {detail}"),
        ErrorKind::Unsupported => format!("not supported here: {detail}"),
        ErrorKind::Other => detail.to_string(),
    }
}

fn describe_reason(error: &hoplix_core::Error) -> Option<String> {
    let reason = error.reason()?;
    let address = error.address();
    let target = address.map_or_else(|| error.detail().to_string(), ToString::to_string);
    let target = shown_name(&target);
    Some(match reason {
        Reason::TimedOut => format!(
            "no answer from {target} in time: the server may be offline or a firewall may drop the connection; some servers also block an address for a while after failed sign-ins"
        ),
        Reason::Refused => format!("{target} refused the connection: check the host name and port"),
        Reason::HostNotFound => format!(
            "host not found: {}",
            shown_name(address.map_or(error.detail(), |address| &address.host))
        ),
        Reason::Unreachable => format!("{target} cannot be reached from this network"),
        Reason::NotConnected => format!("not connected to {target}"),
    })
}

// Platform

#[cfg(windows)]
#[allow(unsafe_code)]
fn restrict_dll_search() {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // Dependencies such as the windows crate can load libraries by name at runtime; without
    // this they would also be looked up next to the exe and in the working directory. Static
    // imports are covered by /DEPENDENTLOADFLAG in build/resources.rs.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

#[cfg(not(windows))]
fn restrict_dll_search() {}

#[cfg(test)]
mod tests;
