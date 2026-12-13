use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hoplix_core::{
    BoxFuture, CompareOptions, Conflict, ConflictDecision, ConnectionParams, Entry, EntryKind,
    Error, ErrorKind, ExistingName, FileSystem, HostAddress, JobSnapshot, LocalFileSystem,
    Protocol, Reader, Site, SyncDirection, SyncEndpoint, SyncMode, SyncOptions, Writer,
    public_key_path,
};

use super::*;
use crate::arguments::Options;
use crate::connection::{authentication, host_key_approver, next_trust, refused_anonymous};
use crate::keys::{authorized_entry, create_key, ssh_site};
use crate::renaming::rename_entries;
use crate::sites::secret;
use crate::sync::{
    MissingFolder, compare_folders, compare_options, folder, missing_folder_line, plan_lines,
    refused, synchronise, unreadable_summary,
};
use crate::target::Target;
use crate::transfers::{completed_line, conflict_answer, transfer};

// Secrets

#[test]
fn missing_variables_are_described_without_their_name() {
    let error = secret("HOPLIX_MISSING_MARKER", "proxy password").expect_err("set");
    assert!(error.contains("proxy password"));
    assert!(!error.contains("MARKER"));
}

// Server roots

#[derive(Debug)]
struct Mapped {
    base: PathBuf,
    denied: Option<&'static str>,
}

impl Mapped {
    fn local(&self, path: &str) -> String {
        self.base
            .join(path.trim_start_matches('/'))
            .to_string_lossy()
            .into_owned()
    }
}

impl FileSystem for Mapped {
    fn label(&self) -> Option<String> {
        Some("demo@files.example.test:2222".to_string())
    }

    fn home(&self) -> BoxFuture<'_, hoplix_core::Result<String>> {
        Box::pin(async { Ok("/".to_string()) })
    }

    fn list(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Vec<Entry>>> {
        if self.denied == Some(path) {
            return Box::pin(async {
                Err(Error::new(ErrorKind::PermissionDenied, "access denied"))
            });
        }
        LocalFileSystem.list(&self.local(path))
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Entry>> {
        LocalFileSystem.metadata(&self.local(path))
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        LocalFileSystem.create_directory(&self.local(path))
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        LocalFileSystem.remove_file(&self.local(path))
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        LocalFileSystem.remove_directory(&self.local(path))
    }

    fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        LocalFileSystem.rename(&self.local(from), &self.local(to))
    }

    fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, hoplix_core::Result<Reader>> {
        LocalFileSystem.open_read(&self.local(path), offset)
    }

    fn open_write(&self, path: &str, offset: u64) -> BoxFuture<'_, hoplix_core::Result<Writer>> {
        LocalFileSystem.open_write(&self.local(path), offset)
    }

    fn join(&self, base: &str, name: &str) -> String {
        format!("{}/{name}", base.trim_end_matches('/'))
    }

    fn parent(&self, path: &str) -> Option<String> {
        let trimmed = path.trim_end_matches('/');
        match trimmed.rfind('/') {
            _ if trimmed.is_empty() => None,
            Some(0) => Some("/".to_string()),
            Some(index) => Some(trimmed[..index].to_string()),
            None => None,
        }
    }
}

fn server_root(name: &str) -> (PathBuf, Opened) {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let server = directory.join("server");
    std::fs::create_dir_all(server.join("docs")).expect("creating failed");
    std::fs::write(server.join("top.txt"), b"top").expect("writing failed");
    std::fs::write(server.join("docs").join("a.txt"), b"a").expect("writing failed");
    let opened = Opened {
        file_system: Arc::new(Mapped {
            base: server,
            denied: None,
        }),
        path: "/".to_string(),
        max_transfers: None,
    };
    (directory, opened)
}

fn local_target(path: &Path) -> Opened {
    Opened {
        file_system: Arc::new(LocalFileSystem),
        path: path.to_string_lossy().into_owned(),
        max_transfers: None,
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("no runtime")
        .block_on(future)
}

#[test]
fn refused_anonymous_sign_ins_ask_for_a_user_name() {
    let params = |text: &str| {
        let Ok(Target::Remote(remote)) = Target::parse(text) else {
            panic!("{text} is not a server address");
        };
        ConnectionParams {
            protocol: remote.protocol,
            host: remote.host.clone(),
            port: remote.port,
            username: remote.username.clone(),
            authentication: authentication(&remote, &Options::default()).expect("no sign-in"),
        }
    };
    let anonymous = params("ftp://127.0.0.1:2221/");
    let refused = Error::new(ErrorKind::AuthenticationFailed, anonymous.label());
    let message = refused_anonymous(&anonymous, &refused).expect("no anonymous hint");
    assert!(message.starts_with(
        "the server 127.0.0.1:2221 refused the anonymous sign-in; it probably does not allow it."
    ));
    assert!(message.contains("ftp://<user>@127.0.0.1:2221/ with --password-env <name>"));
    assert!(!message.contains("Check"));

    let proxy = Error::new(
        ErrorKind::AuthenticationFailed,
        "the proxy rejected the user name or password",
    );
    assert_eq!(refused_anonymous(&anonymous, &proxy), None);
    let jump = refused.clone().at_hop("jump.example.test");
    assert_eq!(refused_anonymous(&anonymous, &jump), None);
    let offline = Error::new(ErrorKind::ConnectionFailed, anonymous.label());
    assert_eq!(refused_anonymous(&anonymous, &offline), None);

    let named = ConnectionParams {
        username: "demo".to_string(),
        ..anonymous
    };
    let failed = Error::new(ErrorKind::AuthenticationFailed, named.label());
    assert_eq!(refused_anonymous(&named, &failed), None);
    assert_eq!(describe(failed), "sign-in failed for demo@127.0.0.1:2221");
}
#[test]
fn copying_a_server_root_uses_the_host_name() {
    let (directory, source) = server_root("root-copy");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let result = block_on(transfer(
        &source,
        &local_target(&target),
        true,
        &Options::default(),
    ));
    assert_eq!(result, Ok(()));
    let copied = target.join("files.example.test_2222");
    assert_eq!(
        std::fs::read(copied.join("top.txt")).expect("top.txt missing"),
        b"top"
    );
    assert!(copied.join("docs").join("a.txt").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn synchronising_from_a_server_root_needs_no_name() {
    let (directory, source) = server_root("root-sync");
    let target = directory.join("mirror");
    let result = block_on(synchronise(
        &source,
        &local_target(&target),
        true,
        &Options::default(),
    ));
    assert_eq!(result, Ok(()));
    assert_eq!(
        std::fs::read(target.join("top.txt")).expect("top.txt missing"),
        b"top"
    );
    assert!(target.join("docs").join("a.txt").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn synchronising_creates_every_missing_level_of_the_target() {
    let (directory, source) = server_root("nested-sync");
    let local = directory
        .join("local")
        .join("does")
        .join("not")
        .join("exist");
    assert_eq!(
        block_on(synchronise(
            &source,
            &local_target(&local),
            true,
            &Options::default()
        )),
        Ok(())
    );
    assert!(local.join("docs").join("a.txt").is_file());

    let (server_directory, server) = server_root("nested-sync-server");
    let remote = Opened {
        path: "/x/a/b".to_string(),
        ..server
    };
    let back = directory.join("back");
    std::fs::create_dir_all(&back).expect("creating failed");
    std::fs::write(back.join("b.txt"), b"b").expect("writing failed");
    assert_eq!(
        block_on(synchronise(
            &local_target(&back),
            &remote,
            true,
            &Options::default()
        )),
        Ok(())
    );
    assert!(server_directory.join("server/x/a/b/b.txt").is_file());
    std::fs::remove_dir_all(server_directory).expect("cleaning up failed");
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn copies_into_missing_parent_folders_create_them() {
    let (directory, source) = server_root("nested-copy");
    let folder_target = directory.join("one").join("two").join("copy");
    assert_eq!(
        block_on(transfer(
            &source,
            &local_target(&folder_target),
            true,
            &Options::default()
        )),
        Ok(())
    );
    assert!(folder_target.join("docs").join("a.txt").is_file());

    let file_source = Opened {
        path: "/top.txt".to_string(),
        ..source
    };
    let file_target = directory.join("three").join("four").join("top.txt");
    assert_eq!(
        block_on(transfer(
            &file_source,
            &local_target(&file_target),
            false,
            &Options::default()
        )),
        Ok(())
    );
    assert_eq!(std::fs::read(&file_target).expect("missing"), b"top");

    let blocked = directory.join("blocker");
    std::fs::write(&blocked, b"x").expect("writing failed");
    let result = block_on(transfer(
        &file_source,
        &local_target(&blocked.join("sub").join("top.txt")),
        false,
        &Options::default(),
    ));
    assert!(result.is_err());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn copies_onto_themselves_are_refused_and_change_nothing() {
    let directory =
        std::env::temp_dir().join(format!("hoplix-cli-onto-itself-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let folder = directory.join("folder");
    std::fs::create_dir_all(folder.join("sub")).expect("creating failed");
    let notes = folder.join("notes.txt");
    std::fs::write(&notes, b"keep me").expect("writing failed");
    let options = Options::default();

    for target in [folder.clone(), notes.clone()] {
        let error = block_on(transfer(
            &local_target(&notes),
            &local_target(&target),
            false,
            &options,
        ))
        .expect_err("copied onto itself");
        assert!(error.contains("the same file"), "{error}");
    }
    for target in [directory.clone(), folder.join("sub").join("new")] {
        let error = block_on(transfer(
            &local_target(&folder),
            &local_target(&target),
            true,
            &options,
        ))
        .expect_err("copied into itself");
        assert!(error.contains("cannot be copied into itself"), "{error}");
    }
    assert!(!folder.join("sub").join("new").exists());
    assert_eq!(std::fs::read(&notes).expect("reading failed"), b"keep me");

    let keep_both = Options {
        keep_both: true,
        ..Options::default()
    };
    assert_eq!(
        block_on(transfer(
            &local_target(&notes),
            &local_target(&folder),
            false,
            &keep_both
        )),
        Ok(())
    );
    assert_eq!(
        std::fs::read(folder.join("notes (1).txt")).expect("the copy is missing"),
        b"keep me"
    );

    for (target, recursive) in [(folder.clone(), false), (folder.join("sub"), true)] {
        let local = folder.to_string_lossy().into_owned();
        let result = block_on(async {
            tokio::time::timeout(
                Duration::from_secs(10),
                watch(&local, &local_target(&target), recursive, &options),
            )
            .await
        });
        let error = result
            .expect("the watch started")
            .expect_err("watched into itself");
        assert!(error.contains("the watched folder or inside it"), "{error}");
    }
    assert_eq!(std::fs::read(&notes).expect("reading failed"), b"keep me");
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn unreadable_folders_do_not_keep_the_rest_from_being_copied() {
    let directory =
        std::env::temp_dir().join(format!("hoplix-cli-unreadable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let server = directory.join("server");
    std::fs::create_dir_all(server.join("docs").join("locked")).expect("creating failed");
    std::fs::write(server.join("docs").join("a.txt"), b"a").expect("writing failed");
    let copy = directory.join("copy");
    std::fs::create_dir_all(&copy).expect("creating failed");
    let denied = Opened {
        file_system: Arc::new(Mapped {
            base: server,
            denied: Some("/docs/locked"),
        }),
        path: "/docs".to_string(),
        max_transfers: None,
    };

    let error = block_on(transfer(
        &denied,
        &local_target(&copy),
        true,
        &Options::default(),
    ))
    .expect_err("the locked folder was not reported");
    assert!(error.contains("permission denied"), "{error}");
    assert_eq!(
        std::fs::read(copy.join("docs").join("a.txt")).expect("a.txt was not copied"),
        b"a"
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn resume_completes_smaller_files_and_keeps_larger_ones() {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let existing = target.join("data.txt");
    let options = Options {
        resume: true,
        ..Options::default()
    };

    for (before, after) in [
        (&b"edited locally"[..], &b"edited locally"[..]),
        (b"0123", b"0123456789"),
    ] {
        std::fs::write(&existing, before).expect("writing failed");
        assert_eq!(
            block_on(transfer(
                &local_target(&source),
                &local_target(&target),
                false,
                &options
            )),
            Ok(())
        );
        assert_eq!(std::fs::read(&existing).expect("reading failed"), after);
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn a_missing_target_keeps_the_abilities_of_its_file_system() {
    let local = SyncEndpoint::new(Arc::new(LocalFileSystem), "source");
    let missing = SyncEndpoint::new(
        Arc::new(MissingFolder(Arc::new(LocalFileSystem))),
        "missing",
    );
    let options = SyncOptions {
        compare: CompareOptions::default(),
        direction: SyncDirection::LeftToRight,
        mode: SyncMode::Update,
        delete_extra: false,
    }
    .for_endpoints(&local, &missing);
    assert!(options.targets_ignoring_modified().is_empty());
    assert!(missing.file_system.can_set_modified());
    assert_eq!(
        missing.file_system.check_name("a:b").is_ok(),
        LocalFileSystem.check_name("a:b").is_ok()
    );

    let remote = MissingFolder(Arc::new(Mapped {
        base: PathBuf::from("unused"),
        denied: None,
    }));
    assert_eq!(
        remote.label().as_deref(),
        Some("demo@files.example.test:2222")
    );
    assert!(remote.is_remote());
}

// Host key trust

const JUMP: &str = "bastion.example.test";
const TARGET: &str = "127.0.0.1";
const SHARED: &str = "SHA256:shared";

fn unknown(host: &str, hop: Option<&str>) -> Error {
    let error = Error::new(ErrorKind::UnknownHostKey, SHARED).at_address(host, 22);
    match hop {
        Some(label) => error.at_hop(label),
        None => error,
    }
}

fn accepting(remember: bool) -> Options {
    Options {
        accept_host_key: !remember,
        remember_host_key: remember,
        ..Options::default()
    }
}

#[test]
fn every_hop_is_trusted_on_its_own_even_with_the_same_key() {
    let options = accepting(false);
    let jump_label = format!("hop@{JUMP}");
    let (jump, notice) =
        next_trust(unknown(JUMP, Some(&jump_label)), &[], 2, TARGET, &options).expect("jump");
    assert_eq!(jump.address, HostAddress::new(JUMP, 22));
    assert!(!jump.remember);
    assert_eq!(
        notice,
        format!("Trusting server key {SHARED} of {jump_label}")
    );

    let trusted = vec![jump];
    let (target, notice) =
        next_trust(unknown(TARGET, None), &trusted, 2, TARGET, &options).expect("target");
    assert_eq!(target.address, HostAddress::new(TARGET, 22));
    assert_eq!(notice, format!("Trusting server key {SHARED} of {TARGET}"));

    let error = next_trust(
        unknown(JUMP, Some(&jump_label)),
        &trusted,
        2,
        TARGET,
        &options,
    )
    .expect_err("trusted twice");
    assert_eq!(
        error,
        format!("unknown server key: {SHARED} (at {jump_label})")
    );
    let trusted = vec![trusted[0].clone(), target];
    assert!(next_trust(unknown("third.test", None), &trusted, 2, TARGET, &options).is_err());
}

#[test]
fn keys_are_only_approved_with_the_option_and_once_per_hop() {
    let refused = host_key_approver(Arc::default(), 1, TARGET, &Options::default());
    assert_eq!(refused(&unknown(TARGET, None)), None);

    let trusted = Arc::default();
    let approver = host_key_approver(Arc::clone(&trusted), 2, TARGET, &accepting(true));
    let jump = approver(&unknown(JUMP, Some("hop"))).expect("jump");
    assert_eq!(jump.address, HostAddress::new(JUMP, 22));
    assert!(jump.remember);
    assert_eq!(approver(&unknown(JUMP, Some("hop"))), None);
    let changed = Error::new(ErrorKind::HostKeyChanged, SHARED).at_address(TARGET, 22);
    assert_eq!(approver(&changed), None);
    assert!(approver(&unknown(TARGET, None)).is_some());
    assert_eq!(approver(&unknown("third.test", None)), None);
    assert_eq!(trusted.lock().expect("poisoned").len(), 2);
}

// Terminal escapes

const HOSTILE_HOP: &str = "u\u{1b}]52;c;YQ==\u{7}@h\u{202e}op.example.test:22";
const SHOWN_HOP: &str = r"u\u{1b}]52;c;YQ==\u{7}@hop.example.test:22";

fn assert_no_raw_controls(text: &str) {
    assert!(
        !text.contains(['\u{1b}', '\u{7}', '\u{202e}']),
        "raw control character in {text:?}"
    );
}

#[test]
fn hop_names_in_errors_are_shown_once_and_without_control_characters() {
    let failed = Error::new(ErrorKind::ConnectionFailed, "timed out").at_hop(HOSTILE_HOP);
    let text = describe(failed);
    assert_no_raw_controls(&text);
    assert_eq!(
        text,
        format!("connection failed: timed out (at {SHOWN_HOP})")
    );

    let named = Error::new(ErrorKind::AuthenticationFailed, HOSTILE_HOP).at_hop(HOSTILE_HOP);
    assert_eq!(describe(named), format!("sign-in failed for {SHOWN_HOP}"));
}

#[test]
fn failed_connections_name_the_reason_and_the_server() {
    let late = Error::timed_out("files.example.test", 22);
    assert_eq!(
        describe(late),
        "no answer from files.example.test:22 in time: the server may be offline or a firewall may drop the connection; some servers also block an address for a while after failed sign-ins"
    );
    let failed = |reason| {
        Error::new(ErrorKind::ConnectionFailed, "files.example.test: os error")
            .at_address("files.example.test", 2121)
            .because(reason)
    };
    assert_eq!(
        describe(failed(Reason::Refused)),
        "files.example.test:2121 refused the connection: check the host name and port"
    );
    assert_eq!(
        describe(failed(Reason::HostNotFound)),
        "host not found: files.example.test"
    );
    assert_eq!(
        describe(failed(Reason::Unreachable)),
        "files.example.test:2121 cannot be reached from this network"
    );
    let proxied = failed(Reason::Refused).at_hop("socks5://proxy.example.test:1080");
    assert_eq!(
        describe(proxied),
        "files.example.test:2121 refused the connection: check the host name and port (at socks5://proxy.example.test:1080)"
    );
    let hostile = Error::timed_out("h\u{202e}ost.example.test", 22);
    assert_no_raw_controls(&describe(hostile));
}

#[test]
fn host_key_notices_show_the_hop_without_control_characters() {
    let (_, notice) = next_trust(
        unknown(JUMP, Some(HOSTILE_HOP)),
        &[],
        2,
        TARGET,
        &accepting(false),
    )
    .expect("jump");
    assert_no_raw_controls(&notice);
    assert_eq!(
        notice,
        format!("Trusting server key {SHARED} of {SHOWN_HOP}")
    );

    let refused = next_trust(
        unknown(JUMP, Some(HOSTILE_HOP)),
        &[],
        2,
        TARGET,
        &Options::default(),
    )
    .expect_err("not accepted");
    assert_no_raw_controls(&refused);
    assert!(refused.starts_with(&format!("the server key of {SHOWN_HOP} is not trusted")));
}

#[test]
fn refused_anonymous_sign_ins_show_the_host_without_control_characters() {
    let params = ConnectionParams {
        protocol: Protocol::Ftp,
        host: "ftp\u{1b}[2J\u{202e}.example.test".to_string(),
        port: 21,
        username: hoplix_core::ANONYMOUS_USER.to_string(),
        authentication: hoplix_core::Authentication::anonymous(),
    };
    let refused = Error::new(ErrorKind::AuthenticationFailed, params.label());
    let message = refused_anonymous(&params, &refused).expect("no anonymous hint");
    assert_no_raw_controls(&message);
    assert!(message.starts_with(r"the server ftp\u{1b}[2J.example.test"));
    assert!(message.contains(r"ftp://<user>@ftp\u{1b}[2J.example.test"));
}

// Transfers

fn finished(transferred: u64, existing_bytes: u64, skipped: usize) -> JobSnapshot {
    JobSnapshot {
        id: 1,
        name: "demo.iso".to_string(),
        source_path: "/srv/demo.iso".to_string(),
        target_path: "demo.iso".to_string(),
        is_directory: false,
        status: hoplix_core::JobStatus::Completed,
        transferred,
        existing_bytes,
        total: Some(transferred),
        files_done: 1,
        files_total: Some(1),
        skipped,
        rejected: Vec::new(),
        bytes_per_second: 0.0,
        current_file: None,
        checksum: None,
        elapsed: Duration::ZERO,
    }
}

#[test]
fn resumed_copies_report_only_the_transferred_bytes() {
    assert_eq!(
        completed_line(&finished(1000, 0, 0)),
        "1 file(s), 1000 bytes copied to demo.iso"
    );
    assert_eq!(
        completed_line(&finished(1000, 400, 0)),
        "1 file(s), 600 bytes copied to demo.iso (resumed after 400 bytes that were already there)"
    );
    assert_eq!(
        completed_line(&finished(1000, 1000, 1)),
        "0 file(s), 0 bytes copied to demo.iso, 1 skipped because they already exist"
    );
}

// Renaming

#[test]
fn renaming_previews_applies_and_refuses_conflicts() {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating failed");
    for name in ["a.txt", "b.txt", "notes.md"] {
        std::fs::write(directory.join(name), name).expect("writing failed");
    }
    let names = || {
        let mut names: Vec<String> = std::fs::read_dir(&directory)
            .expect("reading failed")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    };
    let opened = local_target(&directory);
    let options = |find: &str, dry_run: bool| Options {
        find: Some(find.to_string()),
        replace: Some("x".to_string()),
        dry_run,
        ..Options::default()
    };
    block_on(rename_entries(
        &opened,
        String::new(),
        &options(".txt", true),
    ))
    .expect("dry run failed");
    assert_eq!(names(), ["a.txt", "b.txt", "notes.md"]);
    let error = block_on(rename_entries(
        &opened,
        "same".to_string(),
        &Options::default(),
    ))
    .expect_err("duplicates were renamed");
    assert!(error.contains("3 name(s) have a problem"), "{error}");
    block_on(rename_entries(
        &opened,
        "[C]-[N][E]".to_string(),
        &options(".txt", false),
    ))
    .expect("renaming failed");
    assert_eq!(names(), ["1-ax", "2-bx", "3-notes.md"]);
    std::fs::remove_dir_all(&directory).expect("cleaning up failed");
}

// Synchronising

#[test]
fn a_dry_run_into_a_missing_folder_plans_everything_and_creates_nothing() {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-dry-run-{}", std::process::id()));
    let source = directory.join("source");
    std::fs::create_dir_all(source.join("docs")).expect("creating failed");
    std::fs::write(source.join("docs").join("a.txt"), b"demo").expect("writing failed");
    let target = directory.join("missing");
    let opened = |path: &Path| Opened {
        file_system: Arc::new(LocalFileSystem),
        path: path.to_string_lossy().into_owned(),
        max_transfers: None,
    };
    let options = Options {
        dry_run: true,
        ..Options::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let missing = SyncEndpoint::new(
            Arc::new(MissingFolder(Arc::new(LocalFileSystem))),
            target.to_string_lossy().into_owned(),
        );
        let left = folder(&opened(&source)).await.expect("source");
        let plan = hoplix_core::plan(
            &left,
            &missing,
            &SyncOptions {
                compare: compare_options(true, &options),
                direction: SyncDirection::LeftToRight,
                mode: SyncMode::Update,
                delete_extra: false,
            },
        )
        .await
        .expect("plan");
        assert_eq!(
            plan_lines(&plan),
            ["create    docs/", "copy      docs/a.txt (4 bytes)"]
        );
        assert_eq!(
            synchronise(&opened(&source), &opened(&target), true, &options).await,
            Ok(())
        );
    });
    assert!(!target.exists());
    assert!(missing_folder_line("backup").contains("does not exist yet"));
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn folders_inside_each_other_are_never_synchronised() {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let site = directory.join("site");
    std::fs::create_dir_all(site.join("public")).expect("creating failed");
    std::fs::write(site.join("index.html"), b"index").expect("writing failed");
    std::fs::write(site.join("public").join("app.js"), b"app").expect("writing failed");
    let mirror = Options {
        delete: true,
        ..Options::default()
    };
    let refusal = |source: &Path, target: &Path| {
        block_on(synchronise(
            &local_target(source),
            &local_target(target),
            true,
            &mirror,
        ))
        .expect_err("synchronised")
    };
    assert!(refusal(&site.join("public"), &site).contains("lies inside"));
    assert!(refusal(&site, &site.join("backup")).contains("lies inside"));
    assert!(!site.join("backup").exists());
    assert!(site.join("index.html").is_file());
    assert!(site.join("public").join("app.js").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn remembering_is_asked_for_and_untrusted_keys_are_refused() {
    let (trust, _) =
        next_trust(unknown(TARGET, None), &[], 1, TARGET, &accepting(true)).expect("trust");
    assert!(trust.remember);

    let error = next_trust(unknown(TARGET, None), &[], 1, TARGET, &Options::default())
        .expect_err("trusted without asking");
    assert!(error.starts_with(&format!(
        "the server key of {TARGET} is not trusted ({SHARED})"
    )));

    let certificate = Error::new(ErrorKind::UntrustedCertificate, SHARED).at_address(TARGET, 990);
    let (trust, notice) =
        next_trust(certificate, &[], 1, TARGET, &accepting(false)).expect("certificate");
    assert_eq!(trust.address, HostAddress::new(TARGET, 990));
    assert_eq!(notice, format!("Trusting certificate {SHARED} of {TARGET}"));

    let failed = Error::new(ErrorKind::ConnectionFailed, TARGET).at_address(TARGET, 22);
    assert_eq!(
        next_trust(failed, &[], 1, TARGET, &accepting(false)),
        Err(format!("connection failed: {TARGET}"))
    );
}

// Comparing

#[test]
fn comparing_fails_after_the_output_when_a_folder_cannot_be_read() {
    let (directory, source) = server_root("compare-unreadable");
    let server = directory.join("server");
    std::fs::create_dir_all(server.join("docs").join("locked")).expect("creating failed");
    let copy = directory.join("copy");
    std::fs::create_dir_all(copy.join("docs").join("locked")).expect("creating failed");
    std::fs::write(copy.join("top.txt"), b"top").expect("writing failed");
    let target = local_target(&copy);

    let complete = block_on(compare_folders(&source, &target, true, &Options::default()));
    assert_eq!(complete, Ok(()));

    let denied = Opened {
        file_system: Arc::new(Mapped {
            base: server,
            denied: Some("/docs/locked"),
        }),
        path: "/".to_string(),
        max_transfers: None,
    };
    let incomplete = block_on(compare_folders(&denied, &target, true, &Options::default()));
    assert_eq!(incomplete, Err(unreadable_summary(1)));
    let planning = Options {
        dry_run: true,
        ..Options::default()
    };
    let planned = block_on(synchronise(&denied, &target, true, &planning));
    assert_eq!(planned, Ok(()));
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// SSH keys

#[test]
fn keygen_writes_both_files_and_keeps_existing_ones() {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-keygen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let file = directory.join("hoplix_demo_ed25519");
    let options = Options {
        comment: Some("demo@files".to_string()),
        ..Options::default()
    };
    create_key(&file, &options).expect("creating failed");
    assert!(file.is_file() && public_key_path(&file).is_file());
    let first = std::fs::read_to_string(public_key_path(&file)).expect("reading failed");
    assert!(first.starts_with("ssh-ed25519 ") && first.ends_with(" demo@files\n"));

    let error = create_key(&file, &options).expect_err("an existing key was replaced");
    assert!(error.contains("--overwrite"), "{error}");
    assert_eq!(
        std::fs::read_to_string(public_key_path(&file)).expect("reading failed"),
        first
    );
    let replacing = Options {
        overwrite: true,
        ..options
    };
    create_key(&file, &replacing).expect("replacing failed");
    let entry = authorized_entry(&file).expect("the public key was not found");
    assert_ne!(format!("{}\n", entry.line), first);
    assert!(entry.fingerprint.starts_with("SHA256:"));
    assert!(authorized_entry(&directory.join("missing.pub")).is_err());
    let _ = std::fs::remove_dir_all(&directory);
}

// Names that differ only in case

#[derive(Debug)]
struct Spellings;

const SPELLINGS: [(&str, &[u8]); 2] = [("Report.txt", b"upper"), ("report.txt", b"lower")];

fn spelling(name: &str, size: Option<u64>) -> Entry {
    Entry {
        name: name.to_string(),
        kind: if size.is_some() {
            EntryKind::File
        } else {
            EntryKind::Directory
        },
        size,
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

impl FileSystem for Spellings {
    fn home(&self) -> BoxFuture<'_, hoplix_core::Result<String>> {
        Box::pin(async { Ok("/".to_string()) })
    }

    fn list(&self, _path: &str) -> BoxFuture<'_, hoplix_core::Result<Vec<Entry>>> {
        let entries = SPELLINGS
            .iter()
            .map(|(name, content)| spelling(name, Some(content.len() as u64)))
            .collect();
        Box::pin(async move { Ok(entries) })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<Entry>> {
        let name = self.file_name(path).to_string();
        let size = SPELLINGS
            .iter()
            .find(|(spelt, _)| *spelt == name)
            .map(|(_, content)| content.len() as u64);
        Box::pin(async move { Ok(spelling(&name, size)) })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(path)
    }

    fn rename(&self, from: &str, _to: &str) -> BoxFuture<'_, hoplix_core::Result<()>> {
        refused(from)
    }

    fn open_read(&self, path: &str, _offset: u64) -> BoxFuture<'_, hoplix_core::Result<Reader>> {
        let name = self.file_name(path).to_string();
        let content = SPELLINGS
            .iter()
            .find(|(spelt, _)| *spelt == name)
            .map(|(_, content)| content.to_vec())
            .unwrap_or_default();
        Box::pin(async move {
            let reader: Reader = Box::new(std::io::Cursor::new(content));
            Ok(reader)
        })
    }

    fn open_write(&self, path: &str, _offset: u64) -> BoxFuture<'_, hoplix_core::Result<Writer>> {
        refused(path)
    }

    fn join(&self, base: &str, name: &str) -> String {
        format!("{}/{name}", base.trim_end_matches('/'))
    }

    fn parent(&self, path: &str) -> Option<String> {
        path.rsplit_once('/').map(|(parent, _)| parent.to_string())
    }
}

fn case_conflict(existing_name: Option<ExistingName>) -> Conflict {
    Conflict {
        job: 1,
        target_path: "/backup/Report.txt".to_string(),
        source_size: 5,
        target_size: 5,
        can_resume: false,
        existing_name,
        run: 1,
    }
}

#[test]
fn other_spellings_are_skipped_with_both_names() {
    let (decision, warning) = conflict_answer(&case_conflict(Some(ExistingName::DiffersInCase(
        "report.txt".to_string(),
    ))));
    assert_eq!(decision, ConflictDecision::Skip);
    let warning = warning.expect("no warning");
    assert!(warning.contains("/backup/Report.txt"), "{warning}");
    assert!(warning.contains("report.txt, which differs only in upper and lower case"));

    let (decision, warning) = conflict_answer(&case_conflict(Some(ExistingName::Unknown)));
    assert_eq!(decision, ConflictDecision::Skip);
    assert!(
        warning
            .expect("no warning")
            .contains("upper and lower case")
    );
    assert_eq!(
        conflict_answer(&case_conflict(None)).0,
        ConflictDecision::Skip
    );
    assert_eq!(
        conflict_answer(&case_conflict(Some(ExistingName::Same))),
        (ConflictDecision::Overwrite, None)
    );
}

#[test]
fn synchronising_both_spellings_never_overwrites_one_with_the_other() {
    let directory =
        std::env::temp_dir().join(format!("hoplix-cli-spellings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating failed");
    let source = Opened {
        file_system: Arc::new(Spellings),
        path: "/src".to_string(),
        max_transfers: None,
    };
    assert_eq!(
        block_on(synchronise(
            &source,
            &local_target(&directory),
            false,
            &Options::default()
        )),
        Ok(())
    );
    assert_one_spelling_per_name(&directory);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn copying_both_spellings_never_overwrites_one_with_the_other() {
    let directory =
        std::env::temp_dir().join(format!("hoplix-cli-copy-spellings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating failed");
    let source = Opened {
        file_system: Arc::new(Spellings),
        path: "/src".to_string(),
        max_transfers: None,
    };
    assert_eq!(
        block_on(transfer(
            &source,
            &local_target(&directory),
            true,
            &Options::default()
        )),
        Ok(())
    );
    assert_one_spelling_per_name(&directory.join("src"));
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Where the folder ignores case, one spelling arrives and keeps its own content.
fn assert_one_spelling_per_name(directory: &Path) {
    let mut copied: Vec<(String, Vec<u8>)> = std::fs::read_dir(directory)
        .expect("listing failed")
        .map(|entry| {
            let entry = entry.expect("listing failed");
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).expect("reading failed"))
        })
        .collect();
    copied.sort();
    let ignores_case = std::fs::metadata(directory.join("REPORT.TXT")).is_ok();
    if ignores_case {
        assert_eq!(copied.len(), 1, "{copied:?}");
        let (name, content) = &copied[0];
        let source = SPELLINGS.iter().find(|(spelt, _)| spelt == name);
        assert_eq!(
            source.map(|(_, content)| content.to_vec()).as_ref(),
            Some(content)
        );
    } else {
        let expected: Vec<(String, Vec<u8>)> = SPELLINGS
            .iter()
            .map(|(name, content)| (name.to_string(), content.to_vec()))
            .collect();
        assert_eq!(copied, expected);
    }
}

#[test]
fn keys_are_only_copied_to_sites_that_use_sftp() {
    let mut site = Site::new("Web");
    assert_eq!(ssh_site(&site), Ok(()));
    let ftp_address = crate::arguments::parse(
        ["copy-id", "--key", "demo_key.pub", "ftp://demo@files"].map(String::from),
    )
    .map(|_| ());
    for protocol in [Protocol::Ftp, Protocol::FtpsExplicit, Protocol::WebDavs] {
        site.protocol = protocol;
        assert_eq!(ssh_site(&site), ftp_address, "{protocol:?}");
    }
}

// Server names on the terminal

#[test]
fn server_names_are_printed_without_control_characters() {
    let hostile = "evil\u{1b}]52;c;cm0gLXJm\u{7}\u{202E}txt.exe";
    let masked = r"evil\u{1b}]52;c;cm0gLXJm\u{7}txt.exe";
    assert_eq!(
        crate::files::list_line(&spelling(hostile, Some(4))),
        format!("-              4  {masked}")
    );
    let plan = hoplix_core::SyncPlan {
        actions: vec![
            hoplix_core::SyncAction::CreateDirectory {
                side: hoplix_core::Side::Right,
                path: "dir\r".to_string(),
            },
            hoplix_core::SyncAction::Copy {
                from: hoplix_core::Side::Left,
                path: hostile.to_string(),
                size: 4,
                modified: None,
                case_clash: false,
            },
        ],
        rejected: vec!["bad\u{9b}2K".to_string()],
        ..hoplix_core::SyncPlan::default()
    };
    assert_eq!(
        plan_lines(&plan),
        [
            r"create    dir\r/".to_string(),
            format!("copy      {masked} (4 bytes)"),
            r"skip      bad\u{9b}2K (name not allowed here)".to_string(),
        ]
    );
}

#[test]
fn copied_lines_mask_the_target() {
    let job = JobSnapshot {
        target_path: "dir\u{1b}x".to_string(),
        ..finished(1000, 400, 0)
    };
    assert_eq!(
        crate::transfers::copied_to_line(&job),
        r"1 file(s), 600 bytes copied to dir\u{1b}x"
    );
    assert_eq!(
        completed_line(&job),
        r"1 file(s), 600 bytes copied to dir\u{1b}x (resumed after 400 bytes that were already there)"
    );
}

#[test]
fn server_paths_in_messages_are_masked() {
    let opened = |path: &str| Opened {
        file_system: Arc::new(Spellings),
        path: path.to_string(),
        max_transfers: None,
    };
    let options = Options::default();
    assert_eq!(
        block_on(transfer(
            &opened("/home\u{1b}[2J"),
            &opened("/backup"),
            false,
            &options
        )),
        Err(r"/home\u{1b}[2J is a folder: add -r to copy it".to_string())
    );
    assert_eq!(
        block_on(transfer(
            &opened("/home"),
            &opened("/backup\u{7}/Report.txt"),
            true,
            &options
        )),
        Err(r"/backup\u{7}/Report.txt is a file, not a folder".to_string())
    );
    assert_eq!(
        block_on(folder(&opened("/backup\u{7}/Report.txt"))).map(|_| ()),
        Err(r"/backup\u{7}/Report.txt is not a folder".to_string())
    );
    let endpoint = SyncEndpoint::new(Arc::new(Spellings), "/home\u{9b}2K".to_string());
    assert_eq!(
        crate::sync::times_note(&endpoint),
        r"/home\u{9b}2K cannot keep modification times; files that are newer there are compared by size"
    );
}
