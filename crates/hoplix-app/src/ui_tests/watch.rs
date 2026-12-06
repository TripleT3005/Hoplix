use super::*;
use crate::app::{Dialog, LoadState, TabId};
use crate::commands::{Action, Palette};
use crate::watch::WatchMessage;

// Constants

const SERVER: &str = "demo@files.example.test";
const MENU_ENTRY: &str = "Keep server folder up to date…";
const STOP_ENTRY: &str = "Stop keeping the server folder up to date";
const FIRST_UPLOAD: &str =
    "First upload everything that differs now (otherwise only future changes)";

// Helpers

fn connected(name: &str, layout: Layout, prepare: impl FnOnce(&TestRoot)) -> (Harness, TabId) {
    let mut harness = Harness::start(name, layout, prepare);
    harness.app.focused_pane = harness.app.panes.len() - 1;
    let server = fakes::Folder::remote(&harness.root.remote(), SERVER.to_string());
    harness.send(Message::Connected(Ok(server)));
    let remote = harness.tab().id;
    assert!(harness.tab().file_system.label().is_some());
    (harness, remote)
}

fn poll(harness: &mut Harness) {
    harness.send(Message::Watch(WatchMessage::Poll));
}

fn settle(harness: &mut Harness) {
    poll(harness);
    poll(harness);
}

fn set_interval(harness: &mut Harness, text: &str) {
    let inputs = harness.inputs();
    let interval = inputs[inputs.len() - 2];
    harness.fill_at(interval.center(), text);
}

fn palette_has(harness: &mut Harness, query: &str, label: &str) -> bool {
    harness.app.palette = Some(Palette::default());
    harness.send(Message::PaletteQuery(query.to_string()));
    let found = harness
        .app
        .palette_items()
        .iter()
        .any(|item| item.label == label);
    harness.app.palette = None;
    found
}

fn uploaded(app: &Hoplix) -> usize {
    app.watch.as_ref().map_or(0, |watch| watch.uploaded)
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

// Watching

#[test]
fn watching_uploads_new_and_changed_files_and_deletes_only_when_asked() {
    let (mut harness, _) = connected("watch-upload", Layout::Modern, |root| {
        write_files(&root.data(), &["index.html", "gone.txt"]);
        write_files(&root.remote(), &["gone.txt"]);
    });
    harness.click("…");
    harness.click(MENU_ENTRY);
    assert!(matches!(harness.app.dialog, Some(Dialog::Watch(_))));
    assert!(harness.has("Keep server folder up to date"));
    assert!(harness.has("data"));
    assert!(harness.has(&format!("{SERVER}: remote")));
    harness.click("Also delete on the server what is deleted locally");
    assert!(harness.contains("are also deleted in"));
    harness.click(FIRST_UPLOAD);
    harness.click("Start watching");
    assert!(harness.app.dialog.is_none());
    assert!(
        harness
            .app
            .watch
            .as_ref()
            .is_some_and(crate::watch::FolderWatch::is_running)
    );
    assert!(harness.contains(&format!("Watching: data → {SERVER}: remote")));
    assert!(harness.contains("0 uploaded"));

    let data = harness.root.data();
    write_files(
        &data,
        &["new.txt", "sub/inner.txt", "draft.tmp", "~$report.docx"],
    );
    fs::write(data.join("index.html"), "changed").expect("writing failed");
    poll(&mut harness);
    assert!(harness.app.transfer_jobs.is_empty());
    assert!(harness.contains("pending"));
    poll(&mut harness);
    harness.drive_transfers_until(|app| uploaded(app) == 3);
    let remote = harness.root.remote();
    assert_eq!(read(&remote.join("new.txt")).as_deref(), Some("new.txt"));
    assert_eq!(
        read(&remote.join("sub").join("inner.txt")).as_deref(),
        Some("sub/inner.txt")
    );
    assert_eq!(read(&remote.join("index.html")).as_deref(), Some("changed"));
    assert!(!remote.join("draft.tmp").exists());
    assert!(!remote.join("~$report.docx").exists());
    assert!(harness.contains("3 uploaded"));
    settle(&mut harness);
    assert_eq!(harness.app.transfer_jobs.len(), 3);

    fs::remove_file(data.join("gone.txt")).expect("deleting failed");
    poll(&mut harness);
    assert!(remote.join("gone.txt").exists());
    poll(&mut harness);
    assert!(!remote.join("gone.txt").exists());

    harness.send(Message::RunAction(Action::StopWatching));
    assert!(harness.app.watch.is_none());
    assert!(harness.has("data is no longer watched."));
}

#[test]
fn the_first_run_uploads_differences_and_a_closed_server_tab_stops_watching() {
    let (mut harness, remote_tab) = connected("watch-first", Layout::Classic, |root| {
        write_files(&root.data(), &["a.txt", "docs/b.txt", ".git/config"]);
        write_files(&root.remote(), &["extra.txt"]);
    });
    harness.send(Message::Watch(WatchMessage::Open(Some(remote_tab))));
    let Some(Dialog::Watch(dialog)) = &harness.app.dialog else {
        panic!("the watch dialog is not open");
    };
    assert_eq!(dialog.local, Some(harness.app.panes[0].tabs[0].id));
    assert!(dialog.can_start());
    harness.click("Start watching");
    harness.drive_transfers_until(|app| uploaded(app) == 2);
    let remote = harness.root.remote();
    assert!(remote.join("a.txt").exists());
    assert!(remote.join("docs").join("b.txt").exists());
    assert!(!remote.join(".git").exists());
    assert!(remote.join("extra.txt").exists());

    harness.send(Message::CloseTab(remote_tab));
    assert!(harness.app.watch.is_none());
    assert!(harness.has(&format!(
        "Watching stopped: the server tab {SERVER}: remote was closed."
    )));
}

#[test]
fn a_cancelled_upload_is_not_counted_as_failed() {
    let (mut harness, _) = connected("watch-cancel", Layout::Modern, |_| {});
    harness.send(Message::RunAction(Action::WatchFolder));
    harness.click(FIRST_UPLOAD);
    harness.click("Start watching");
    write_files(&harness.root.data(), &["new.txt"]);
    settle(&mut harness);
    let job = harness.app.transfers.snapshots()[0].id;
    harness.send(Message::Transfer(crate::transfers::TransferAction::Cancel(
        job,
    )));
    harness
        .drive_transfers_until(|app| app.transfer_jobs.iter().all(|job| job.status.is_finished()));
    assert_eq!(
        harness.app.transfer_job(job).map(|job| job.status.clone()),
        Some(hoplix_core::JobStatus::Cancelled)
    );
    assert_eq!(
        harness.app.watch.as_ref().map(|watch| watch.failed),
        Some(0)
    );
    assert!(harness.app.notice.is_none(), "{:?}", harness.app.notice);
}

#[test]
fn changed_files_never_replace_a_server_file_in_another_spelling_unasked() {
    let (mut harness, _) = connected("watch-case", Layout::Modern, |root| {
        write_files(&root.remote(), &["Notes.txt"]);
    });
    let remote = harness.root.remote();
    let ignores_case = remote.join("NOTES.TXT").exists();
    harness.send(Message::RunAction(Action::WatchFolder));
    harness.click(FIRST_UPLOAD);
    harness.click("Start watching");
    write_files(&harness.root.data(), &["notes.txt"]);
    settle(&mut harness);
    harness.drive_transfers_until(|app| {
        app.dialog.is_some() || app.transfer_jobs.iter().all(|job| job.status.is_finished())
    });
    assert_eq!(harness.app.dialog.is_some(), ignores_case);
    if ignores_case {
        assert!(harness.contains(
            "The existing file is named “Notes.txt”: the names differ only in upper and lower case."
        ));
        harness.click("Skip");
        harness.drive_transfers_until(|app| {
            app.transfer_jobs.iter().all(|job| job.status.is_finished())
        });
        assert_eq!(uploaded(&harness.app), 0);
    } else {
        assert_eq!(uploaded(&harness.app), 1);
        assert_eq!(
            read(&remote.join("notes.txt")).as_deref(),
            Some("notes.txt")
        );
    }
    assert_eq!(
        read(&remote.join("Notes.txt")).as_deref(),
        Some("Notes.txt")
    );
}

#[test]
fn without_the_first_upload_missing_server_folders_are_created_before_uploading() {
    let (mut harness, _) = connected("watch-parents", Layout::Modern, |root| {
        write_files(&root.data(), &["sub/old.txt", "sub/inner/keep.txt"]);
    });
    let remote = harness.root.remote();
    fs::remove_dir_all(&remote).expect("deleting failed");
    harness.send(Message::RunAction(Action::WatchFolder));
    harness.click(FIRST_UPLOAD);
    harness.click("Start watching");
    assert!(
        harness
            .app
            .watch
            .as_ref()
            .is_some_and(crate::watch::FolderWatch::is_running)
    );
    assert!(remote.is_dir());
    assert!(!remote.join("sub").exists());

    let data = harness.root.data();
    write_files(&data, &["sub/deep.txt", "sub/inner/more.txt"]);
    settle(&mut harness);
    harness.drive_transfers_until(|app| uploaded(app) == 2);
    assert_eq!(
        read(&remote.join("sub").join("deep.txt")).as_deref(),
        Some("sub/deep.txt")
    );
    assert_eq!(
        read(&remote.join("sub").join("inner").join("more.txt")).as_deref(),
        Some("sub/inner/more.txt")
    );
    assert!(!remote.join("sub").join("old.txt").exists());
    assert_eq!(
        harness.app.watch.as_ref().map(|watch| watch.failed),
        Some(0)
    );
}

#[test]
fn new_and_deleted_folders_show_up_in_the_open_server_list() {
    let (mut harness, _) = connected("watch-refresh", Layout::Modern, |root| {
        write_files(&root.data(), &["first/deep/a.txt", "empty/"]);
    });
    assert!(harness.names().is_empty());
    harness.send(Message::RunAction(Action::WatchFolder));
    harness.click("Also delete on the server what is deleted locally");
    harness.click("Start watching");
    harness.drive_transfers_until(|app| uploaded(app) == 1);
    assert_eq!(harness.names(), ["empty", "first"]);

    let data = harness.root.data();
    write_files(&data, &["second/inner/b.txt"]);
    settle(&mut harness);
    assert_eq!(harness.names(), ["empty", "first", "second"]);
    harness.drive_transfers_until(|app| uploaded(app) == 2);

    fs::remove_dir(data.join("empty")).expect("deleting failed");
    settle(&mut harness);
    assert_eq!(harness.names(), ["first", "second"]);
}

#[test]
fn a_lost_connection_stops_watching_and_wrong_input_cannot_start() {
    let (mut harness, remote_tab) = connected("watch-lost", Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt"]);
    });
    harness.send(Message::RunAction(Action::WatchFolder));
    set_interval(&mut harness, "0");
    assert!(harness.has("Enter a whole number of seconds from 1 to 60."));
    assert!(!harness.app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    set_interval(&mut harness, "5");
    harness.click(FIRST_UPLOAD);
    harness.click("Start watching");
    assert_eq!(
        harness.app.watch.as_ref().map(|watch| watch.interval),
        Some(Duration::from_secs(5))
    );
    assert!(palette_has(&mut harness, "stop keeping", STOP_ENTRY));
    for pane in &mut harness.app.panes {
        for tab in &mut pane.tabs {
            if tab.id == remote_tab {
                tab.state = LoadState::Disconnected;
            }
        }
    }
    poll(&mut harness);
    assert!(harness.app.watch.is_none());
    assert!(harness.has(&format!(
        "Watching stopped: the connection to {SERVER}: remote was lost."
    )));
}

#[test]
fn watching_needs_a_local_and_a_server_tab() {
    let mut harness = Harness::new("watch-alone");
    harness.send(Message::RunAction(Action::WatchFolder));
    assert!(harness.app.dialog.is_none());
    assert!(harness.has("Open a local folder and a server folder in two tabs first."));
}
