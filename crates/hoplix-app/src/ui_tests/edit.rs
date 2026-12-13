use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, Page, TabId};
use crate::edits::{Closing, EditMessage, EditState};

// Constants

const FILE: &str = "notes.txt";
const SERVER: &str = "demo@files.example.test";

// Helpers

fn connected(name: &str) -> Harness {
    connected_to(name, None)
}

fn connected_to(name: &str, writes: Option<Arc<fakes::WriteGate>>) -> Harness {
    let mut harness = Harness::start(name, Layout::Modern, |root| {
        write_files(&root.remote(), &[FILE, "other.txt"]);
        write_files(&root.data(), &["local.txt"]);
    });
    let remote = harness.root.remote();
    let server = match writes {
        Some(writes) => fakes::Folder::remote_behind(&remote, SERVER.to_string(), writes),
        None => fakes::Folder::remote(&remote, SERVER.to_string()),
    };
    harness.send(Message::Connected(Ok(server)));
    assert!(harness.tab().file_system.label().is_some());
    assert_eq!(harness.names(), [FILE, "other.txt"]);
    harness
}

fn remote_tab(harness: &Harness) -> TabId {
    harness.tab().id
}

fn state(app: &Hoplix) -> Option<EditState> {
    app.edits.files.first().map(|file| file.state)
}

fn watching(app: &Hoplix) -> bool {
    state(app) == Some(EditState::Watching)
}

fn local_copy(harness: &Harness) -> PathBuf {
    harness.app.edits.files[0].local_path.clone()
}

fn opened(harness: &Harness) -> Vec<(PathBuf, String)> {
    harness
        .opened
        .lock()
        .expect("the opener list is poisoned")
        .clone()
}

fn is_marked_as_downloaded(path: &Path) -> bool {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    Path::new(&stream).exists()
}

fn poll(harness: &mut Harness) {
    harness.send(Message::Edit(EditMessage::Poll));
}

fn edit_with_f4(harness: &mut Harness) {
    harness.click(FILE);
    harness.key(Named::F4);
    assert_eq!(state(&harness.app), Some(EditState::Downloading));
    assert!(harness.has("Edited files (1)"));
    assert!(harness.has("Downloading…"));
    harness.drive_transfers_until(watching);
}

fn remote_text(harness: &Harness) -> String {
    fs::read_to_string(harness.root.remote().join(FILE)).expect("reading the remote file failed")
}

fn edit_folder(harness: &Harness) -> PathBuf {
    harness
        .app
        .edits
        .root()
        .map(Path::to_path_buf)
        .expect("no edit folder")
}

fn asks_before_closing(app: &Hoplix) -> Option<(Closing, bool)> {
    match &app.dialog {
        Some(Dialog::PendingEdits {
            closing, waiting, ..
        }) => Some((*closing, *waiting)),
        _ => None,
    }
}

// Remote files

#[test]
fn edited_remote_files_are_uploaded_after_a_change() {
    let mut harness = connected("edit-upload");
    edit_with_f4(&mut harness);
    let copy = local_copy(&harness);
    assert!(copy.starts_with(harness.root.temp()));
    assert_eq!(copy.file_name().and_then(|name| name.to_str()), Some(FILE));
    assert_eq!(fs::read_to_string(&copy).expect("reading failed"), FILE);
    assert_eq!(opened(&harness), [(copy.clone(), String::new())]);
    assert!(harness.has("Open, watching for changes"));
    assert_eq!(is_marked_as_downloaded(&copy), cfg!(windows));

    poll(&mut harness);
    assert!(watching(&harness.app));
    assert!(!harness.has("Upload"));

    fs::write(&copy, "changed in the editor").expect("writing failed");
    poll(&mut harness);
    assert_eq!(state(&harness.app), Some(EditState::Changed));
    assert!(harness.has("“notes.txt” was changed."));
    assert_eq!(remote_text(&harness), FILE);

    harness.click("Upload");
    assert_eq!(state(&harness.app), Some(EditState::Uploading));
    harness.drive_transfers_until(watching);
    assert!(harness.app.dialog.is_none());
    assert_eq!(remote_text(&harness), "changed in the editor");
    assert!(harness.has("Open, watching for changes"));
    assert_eq!(harness.app.transfers.snapshots().len(), 2);

    poll(&mut harness);
    assert!(watching(&harness.app));
}

#[test]
fn ignored_changes_stay_local_and_reopening_reuses_the_copy() {
    let mut harness = connected("edit-ignore");
    harness.click("Settings");
    harness.fill("Editor", "my-editor");
    assert_eq!(harness.app.settings.editor, "my-editor");
    assert_ne!(
        Settings::load(Some(&harness.root.config())).editor,
        "my-editor"
    );
    harness.click("Back");
    assert_eq!(
        Settings::load(Some(&harness.root.config())).editor,
        "my-editor"
    );
    assert_eq!(harness.app.page, Page::Browser);

    harness.double_click(FILE);
    assert_eq!(state(&harness.app), Some(EditState::Downloading));
    harness.drive_transfers_until(watching);
    let copy = local_copy(&harness);
    assert_eq!(opened(&harness), [(copy.clone(), String::new())]);

    harness.key(Named::F4);
    assert_eq!(harness.app.edits.files.len(), 1);
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
    assert_eq!(opened(&harness)[1], (copy.clone(), "my-editor".to_string()));

    fs::write(&copy, "local only").expect("writing failed");
    poll(&mut harness);
    harness.click("Ignore");
    assert!(watching(&harness.app));
    poll(&mut harness);
    assert!(watching(&harness.app));
    assert_eq!(remote_text(&harness), FILE);

    harness.click("Stop watching");
    assert!(harness.app.edits.files.is_empty());
    assert!(!harness.has("Edited files (1)"));
}

#[test]
fn automatic_uploads_closing_tabs_and_exiting_clean_up() {
    let mut harness = connected("edit-auto");
    harness.click("Settings");
    harness.click("Upload changes automatically");
    assert!(harness.app.settings.upload_changes_automatically);
    harness.click("Back");

    edit_with_f4(&mut harness);
    let copy = local_copy(&harness);
    fs::write(&copy, "saved and sent").expect("writing failed");
    poll(&mut harness);
    assert_eq!(state(&harness.app), Some(EditState::Uploading));
    harness.drive_transfers_until(watching);
    assert_eq!(remote_text(&harness), "saved and sent");

    let root = harness
        .app
        .edits
        .root()
        .map(Path::to_path_buf)
        .expect("no edit folder");
    assert!(root.is_dir());
    let tab = remote_tab(&harness);
    harness.send(Message::CloseTab(tab));
    assert!(harness.app.edits.files.is_empty());
    assert!(root.is_dir());

    let window = harness.window;
    harness.send(Message::WindowClosing(window, false));
    assert!(!root.exists());
}

#[test]
fn closing_the_window_asks_and_uploads_unsent_edits_first() {
    let mut harness = connected("edit-close-upload");
    edit_with_f4(&mut harness);
    let root = edit_folder(&harness);
    let window = Closing::Window(harness.window);
    // Saved right before closing, so only the check on closing sees it.
    fs::write(local_copy(&harness), "saved just now").expect("writing failed");
    harness.send(Message::WindowClosing(harness.window, false));
    assert_eq!(asks_before_closing(&harness.app), Some((window, false)));
    assert!(harness.has("Edited files are not uploaded"));
    assert!(harness.has(FILE));
    assert!(root.is_dir());

    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    assert_eq!(state(&harness.app), Some(EditState::Changed));
    assert!(root.is_dir());

    harness.send(Message::WindowClosing(harness.window, false));
    harness.click("Upload and close");
    assert_eq!(asks_before_closing(&harness.app), Some((window, true)));
    assert!(harness.has("Hoplix closes as soon as the uploads are finished."));
    assert!(harness.has("notes.txt (uploading…)"));
    assert!(root.is_dir());
    harness.drive_transfers_until(|app| app.dialog.is_none());
    assert_eq!(remote_text(&harness), "saved just now");
    assert!(!root.exists());
}

#[test]
fn closing_without_uploading_drops_the_changes_and_cancelling_keeps_other_dialogs() {
    let mut harness = connected("edit-close-discard");
    edit_with_f4(&mut harness);
    let root = edit_folder(&harness);
    fs::write(local_copy(&harness), "not wanted").expect("writing failed");
    poll(&mut harness);
    harness.click("New folder");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));

    harness.send(Message::WindowClosing(harness.window, false));
    assert!(asks_before_closing(&harness.app).is_some());
    harness.click("Cancel");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));

    harness.send(Message::WindowClosing(harness.window, false));
    harness.click("Close without uploading");
    assert!(!root.exists());
    assert_eq!(remote_text(&harness), FILE);
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
}

#[test]
fn closing_a_tab_waits_for_its_running_upload() {
    let writes = fakes::WriteGate::closed();
    let mut harness = connected_to("edit-close-tab", Some(writes.clone()));
    edit_with_f4(&mut harness);
    let tab = remote_tab(&harness);
    fs::write(local_copy(&harness), "sent before closing").expect("writing failed");
    poll(&mut harness);
    harness.click("Upload");
    assert_eq!(state(&harness.app), Some(EditState::Uploading));

    harness.shortcut("w", Modifiers::CTRL);
    assert_eq!(
        asks_before_closing(&harness.app),
        Some((Closing::Tab(tab), true))
    );
    assert!(harness.has("The tab closes as soon as the uploads are finished."));
    assert!(harness.app.tab_by_id(tab).is_some());
    writes.open();
    harness.drive_transfers_until(|app| app.tab_by_id(tab).is_none());
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.edits.files.is_empty());
    assert_eq!(remote_text(&harness), "sent before closing");
}

#[test]
fn a_failed_upload_asks_again_instead_of_closing() {
    let mut harness = connected("edit-close-failed");
    edit_with_f4(&mut harness);
    let root = edit_folder(&harness);
    let copy = local_copy(&harness);
    fs::write(&copy, "lost on the way").expect("writing failed");
    poll(&mut harness);
    fs::remove_file(&copy).expect("removing failed");

    harness.send(Message::WindowClosing(harness.window, false));
    harness.click("Upload and close");
    harness.drive_transfers_until(|app| state(app) == Some(EditState::Changed));
    assert_eq!(
        asks_before_closing(&harness.app),
        Some((Closing::Window(harness.window), false))
    );
    assert!(harness.contains("could not be uploaded"));
    assert!(root.is_dir());
    assert_eq!(remote_text(&harness), FILE);
}

#[test]
fn failed_downloads_are_reported_and_forgotten() {
    let mut harness = connected("edit-missing");
    harness.click(FILE);
    fs::remove_file(harness.root.remote().join(FILE)).expect("removing failed");
    harness.key(Named::F4);
    harness.drive_transfers_until(|app| app.edits.files.is_empty());
    assert!(opened(&harness).is_empty());
    assert!(harness.has("“notes.txt” could not be downloaded for editing."));
}

// Local files

#[test]
fn local_files_open_in_place() {
    let mut harness = Harness::start("edit-local", Layout::Modern, |root| {
        write_files(&root.data(), &["local.txt", "docs/"]);
    });
    harness.app.settings.editor = "my-editor".to_string();
    let path = harness.root.data().join("local.txt");
    harness.double_click("local.txt");
    harness.key(Named::F4);
    harness.click("Edit");
    assert_eq!(
        opened(&harness),
        [
            (path.clone(), String::new()),
            (path.clone(), "my-editor".to_string()),
            (path, "my-editor".to_string()),
        ]
    );
    assert!(harness.app.edits.files.is_empty());
    assert!(harness.app.transfers.snapshots().is_empty());
    assert!(!is_marked_as_downloaded(
        &harness.root.data().join("local.txt")
    ));

    harness.click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    harness.key(Named::F4);
    assert_eq!(opened(&harness).len(), 3);
}
