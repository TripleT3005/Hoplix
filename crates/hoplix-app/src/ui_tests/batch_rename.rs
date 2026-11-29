use hoplix_core::{CaseChange, RowStatus, SortKey};
use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, TabMessage};
use crate::batch_rename::{BatchRenameDialog, BatchRenameMessage, PATTERN_INPUT_ID};

// Constants

const SERVER: &str = "demo@files.example.test";
const PANE_LABEL: &str = "Rename multiple… (Shift+F2)";
const FILES: [&str; 4] = ["holiday 1.JPG", "holiday 2.JPG", "keep.txt", "notes.txt"];

// Helpers

fn local(name: &str) -> Harness {
    Harness::start(name, Layout::Modern, |root| {
        write_files(&root.data(), &FILES);
    })
}

fn server(name: &str) -> Harness {
    let mut harness = Harness::start(name, Layout::Modern, |root| {
        write_files(&root.remote(), &["1.txt", "2.txt", "3.txt"]);
    });
    let server = fakes::Folder::remote(&harness.root.remote(), SERVER.to_string());
    harness.send(Message::Connected(Ok(server)));
    assert!(harness.tab().file_system.label().is_some());
    harness
}

fn dialog(harness: &Harness) -> &BatchRenameDialog {
    match &harness.app.dialog {
        Some(Dialog::BatchRename(dialog)) => dialog,
        other => panic!("no batch rename dialog: {other:?}"),
    }
}

fn targets(harness: &Harness) -> Vec<String> {
    dialog(harness)
        .plan
        .rows
        .iter()
        .map(|row| row.new.clone())
        .collect()
}

fn statuses(harness: &Harness) -> Vec<RowStatus> {
    dialog(harness)
        .plan
        .rows
        .iter()
        .map(|row| row.status)
        .collect()
}

fn send(harness: &mut Harness, message: BatchRenameMessage) {
    harness.send(Message::BatchRename(message));
}

fn select_holidays(harness: &mut Harness) {
    harness.click("holiday 1.JPG");
    harness.click_with("holiday 2.JPG", Modifiers::CTRL);
}

fn click_last(harness: &mut Harness, text: &str) {
    let found = harness.find_all(text);
    let target = *found
        .last()
        .unwrap_or_else(|| panic!("{text:?} not found in {:?}", harness.texts()));
    harness.click_at(target.center());
}

fn set_pattern(harness: &mut Harness, pattern: &str) {
    let input = harness.input_bounds(PATTERN_INPUT_ID);
    harness.fill_at(input.center(), pattern);
}

fn on_disk(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("reading the folder failed")
        .map(|entry| {
            entry
                .expect("reading an entry failed")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

// Entry points

#[test]
fn the_context_menu_offers_batch_rename_only_for_several_entries() {
    let mut harness = local("rename-context");
    harness.right_click("keep.txt");
    assert!(harness.has("Rename"));
    assert!(!harness.has("Rename multiple…"));
    harness.key(Named::Escape);

    select_holidays(&mut harness);
    harness.right_click("holiday 2.JPG");
    assert!(harness.has("Rename multiple…"));
    click_last(&mut harness, "Rename multiple…");
    assert!(harness.has("Rename 2 items"));
    let shown = dialog(&harness);
    assert_eq!(
        shown
            .sources
            .iter()
            .map(|source| source.name.as_str())
            .collect::<Vec<_>>(),
        ["holiday 1.JPG", "holiday 2.JPG"]
    );
    assert_eq!(shown.others, ["keep.txt", "notes.txt"]);
    assert!(!harness.app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
}

#[test]
fn the_pane_menu_and_the_palette_open_the_dialog() {
    let mut harness = local("rename-entry-points");
    click_last(&mut harness, crate::ui::OVERFLOW_LABEL);
    assert!(harness.has(PANE_LABEL));
    click_last(&mut harness, PANE_LABEL);
    assert!(harness.app.dialog.is_none());

    select_holidays(&mut harness);
    click_last(&mut harness, crate::ui::OVERFLOW_LABEL);
    click_last(&mut harness, PANE_LABEL);
    assert!(matches!(harness.app.dialog, Some(Dialog::BatchRename(_))));
    harness.key(Named::Escape);

    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("rename multiple");
    assert!(harness.has("Rename multiple…"));
    assert!(harness.has("Shift+F2"));
    harness.key(Named::Enter);
    assert!(matches!(harness.app.dialog, Some(Dialog::BatchRename(_))));
}

#[test]
fn shift_f2_opens_batch_rename_and_falls_back_to_rename_for_one_entry() {
    let mut harness = local("rename-shift-f2");
    harness.tap(Key::Named(Named::F2), Modifiers::SHIFT);
    assert!(harness.app.dialog.is_none());

    harness.click("keep.txt");
    harness.tap(Key::Named(Named::F2), Modifiers::SHIFT);
    assert!(matches!(harness.app.dialog, Some(Dialog::Rename { .. })));
    harness.key(Named::Escape);

    select_holidays(&mut harness);
    harness.right_click("holiday 2.JPG");
    assert!(harness.has("Rename multiple…"));
    assert!(harness.has("Shift+F2"));
    harness.key(Named::Escape);
    harness.tap(Key::Named(Named::F2), Modifiers::SHIFT);
    assert!(matches!(harness.app.dialog, Some(Dialog::BatchRename(_))));
}

#[test]
fn the_batch_rename_shortcut_can_be_rebound() {
    let mut harness = local("rename-rebind");
    harness.send(Message::ShowPage(crate::app::Page::Settings));
    harness.click("Keyboard shortcuts");
    let input = harness.input_bounds(crate::shortcut_editor::SEARCH_INPUT);
    harness.fill_at(input.center(), "rename multiple");
    harness.click("Change");
    harness.shortcut("R", Modifiers::CTRL | Modifiers::SHIFT);
    let action = crate::shortcuts::bindable_by_id("file.rename_multiple").expect("unknown action");
    let expected = crate::shortcuts::Shortcut::parse("Ctrl+Shift+R").expect("invalid shortcut");
    assert_eq!(harness.app.settings.shortcuts.bindings(action), [expected]);
    harness.send(Message::ShowPage(crate::app::Page::Browser));
    select_holidays(&mut harness);
    harness.tap(Key::Named(Named::F2), Modifiers::SHIFT);
    assert!(harness.app.dialog.is_none());
    harness.shortcut("R", Modifiers::CTRL | Modifiers::SHIFT);
    assert!(matches!(harness.app.dialog, Some(Dialog::BatchRename(_))));
    harness.key(Named::Escape);
    harness.right_click("holiday 2.JPG");
    assert!(harness.has("Ctrl+Shift+R"));
    assert!(!harness.has("Shift+F2"));
}

// Preview and validation

#[test]
fn the_preview_follows_the_options_and_errors_disable_apply() {
    let mut harness = local("rename-preview");
    select_holidays(&mut harness);
    send(&mut harness, BatchRenameMessage::Open(None));
    set_pattern(&mut harness, "trip_[C][E]");
    send(&mut harness, BatchRenameMessage::CounterPadding("3".into()));
    assert_eq!(targets(&harness), ["trip_001.JPG", "trip_002.JPG"]);
    assert!(harness.has("trip_001.JPG"));
    assert!(harness.has("OK"));
    assert!(harness.has("2 of 2 names change."));
    assert!(dialog(&harness).can_confirm());

    send(&mut harness, BatchRenameMessage::Case(CaseChange::Lower));
    assert_eq!(targets(&harness), ["trip_001.jpg", "trip_002.jpg"]);

    set_pattern(&mut harness, "keep.txt");
    assert_eq!(
        statuses(&harness),
        [RowStatus::Duplicate, RowStatus::Duplicate]
    );
    assert!(harness.has("Conflict: same new name"));
    assert!(!dialog(&harness).can_confirm());
    click_last(&mut harness, "Rename");
    assert!(matches!(harness.app.dialog, Some(Dialog::BatchRename(_))));

    set_pattern(&mut harness, "keep[C].txt");
    send(&mut harness, BatchRenameMessage::CounterStart("0".into()));
    send(&mut harness, BatchRenameMessage::CounterPadding("1".into()));
    send(&mut harness, BatchRenameMessage::Find("keep0".into()));
    send(&mut harness, BatchRenameMessage::Replace("keep".into()));
    assert_eq!(statuses(&harness), [RowStatus::Exists, RowStatus::Ready]);
    assert!(harness.has("Conflict: name exists"));
    assert!(harness.has("1 names have a problem. Change the options to rename."));

    set_pattern(&mut harness, "[N]/x");
    assert_eq!(
        statuses(&harness),
        [RowStatus::InvalidName, RowStatus::InvalidName]
    );
    assert!(harness.has("Invalid name"));

    set_pattern(&mut harness, "[N][E]");
    send(&mut harness, BatchRenameMessage::CounterStep("x".into()));
    assert!(harness.has("Start and step must be whole numbers, digits at most 12."));
    assert!(!dialog(&harness).can_confirm());
    assert_eq!(on_disk(&harness.root.data()), FILES);
}

// Renaming

#[test]
fn applying_renames_local_files_and_keeps_them_selected() {
    let mut harness = local("rename-apply");
    select_holidays(&mut harness);
    send(&mut harness, BatchRenameMessage::Open(None));
    send(&mut harness, BatchRenameMessage::Find("holiday ".into()));
    send(&mut harness, BatchRenameMessage::Replace("trip-".into()));
    send(&mut harness, BatchRenameMessage::Case(CaseChange::Lower));
    click_last(&mut harness, "Rename");
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        on_disk(&harness.root.data()),
        ["keep.txt", "notes.txt", "trip-1.jpg", "trip-2.jpg"]
    );
    assert_eq!(harness.selected(), ["trip-1.jpg", "trip-2.jpg"]);
}

#[test]
fn case_only_renames_work_on_the_local_file_system() {
    let mut harness = local("rename-case");
    select_holidays(&mut harness);
    send(&mut harness, BatchRenameMessage::Open(None));
    send(&mut harness, BatchRenameMessage::Case(CaseChange::Upper));
    assert_eq!(targets(&harness), ["HOLIDAY 1.JPG", "HOLIDAY 2.JPG"]);
    harness.send(Message::DialogConfirmed);
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        on_disk(&harness.root.data()),
        ["HOLIDAY 1.JPG", "HOLIDAY 2.JPG", "keep.txt", "notes.txt"]
    );
    assert_eq!(harness.selected(), ["HOLIDAY 1.JPG", "HOLIDAY 2.JPG"]);
}

#[test]
fn server_renames_swap_names_through_temporary_names() {
    let mut harness = server("rename-swap");
    harness.send(Message::Tab(
        harness.tab().id,
        TabMessage::SortBy(SortKey::Name),
    ));
    assert_eq!(harness.names(), ["3.txt", "2.txt", "1.txt"]);
    harness.shortcut("a", Modifiers::CTRL);
    send(&mut harness, BatchRenameMessage::Open(None));
    assert!(!dialog(&harness).case_insensitive);
    set_pattern(&mut harness, "[C][E]");
    assert_eq!(targets(&harness), ["1.txt", "2.txt", "3.txt"]);
    assert_eq!(
        statuses(&harness),
        [RowStatus::Ready, RowStatus::Unchanged, RowStatus::Ready]
    );
    click_last(&mut harness, "Rename");
    assert!(harness.app.dialog.is_none());
    for (name, content) in [("1.txt", "3.txt"), ("2.txt", "2.txt"), ("3.txt", "1.txt")] {
        let text = fs::read_to_string(harness.root.remote().join(name)).expect("reading failed");
        assert_eq!(text, content, "{name}");
    }
    assert_eq!(on_disk(&harness.root.remote()), ["1.txt", "2.txt", "3.txt"]);
}

#[test]
fn a_failed_step_stops_and_undo_restores_the_done_renames() {
    let mut harness = server("rename-undo");
    harness.shortcut("a", Modifiers::CTRL);
    send(&mut harness, BatchRenameMessage::Open(None));
    set_pattern(&mut harness, "new-[N][E]");
    assert!(dialog(&harness).can_confirm());
    fs::write(harness.root.remote().join("new-2.txt"), "demo").expect("writing failed");
    click_last(&mut harness, "Rename");

    let failure = dialog(&harness).failure.clone().expect("no failure");
    assert_eq!(
        failure.renamed,
        [("1.txt".to_string(), "new-1.txt".to_string())]
    );
    assert!(harness.contains("Renaming stopped:"));
    assert!(harness.has("Already renamed:"));
    assert!(harness.has("1.txt → new-1.txt"));
    assert!(harness.has("Undo"));
    assert!(!harness.app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    assert!(harness.names().contains(&"new-1.txt".to_string()));

    click_last(&mut harness, "Undo");
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        on_disk(&harness.root.remote()),
        ["1.txt", "2.txt", "3.txt", "new-2.txt"]
    );
    assert!(harness.selected().contains(&"1.txt".to_string()));
}

#[test]
fn closing_after_a_failure_keeps_the_done_renames() {
    let mut harness = server("rename-close");
    harness.shortcut("a", Modifiers::CTRL);
    send(&mut harness, BatchRenameMessage::Open(None));
    set_pattern(&mut harness, "x[N][E]");
    fs::write(harness.root.remote().join("x3.txt"), "demo").expect("writing failed");
    harness.send(Message::DialogConfirmed);
    assert_eq!(
        dialog(&harness)
            .failure
            .as_ref()
            .map(|failure| failure.renamed.len()),
        Some(2)
    );
    click_last(&mut harness, "Close");
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        on_disk(&harness.root.remote()),
        ["3.txt", "x1.txt", "x2.txt", "x3.txt"]
    );
}

// Layout

#[test]
fn the_dialog_fits_a_small_window() {
    let mut harness = local("rename-small");
    harness.resize(Size::new(760.0, 560.0));
    select_holidays(&mut harness);
    send(&mut harness, BatchRenameMessage::Open(None));
    for label in ["Pattern", "Find", "Counter", "Case", "New name", "Cancel"] {
        let bounds = harness.bounds(label);
        assert!(
            bounds.y >= 0.0 && bounds.y + bounds.height <= 560.0,
            "{label} is outside: {bounds:?}"
        );
    }
    let apply = *harness.find_all("Rename").last().expect("no apply button");
    assert!(apply.x + apply.width <= 760.0 && apply.y + apply.height <= 560.0);
    let preview = harness.bounds("Cancel").y - harness.bounds("New name").y;
    assert!(preview >= 150.0, "the preview is only {preview} px high");
}

#[test]
fn the_small_dialog_keeps_room_for_notices() {
    let mut harness = local("rename-small-notices");
    harness.resize(Size::new(760.0, 560.0));
    select_holidays(&mut harness);
    send(&mut harness, BatchRenameMessage::Open(None));
    send(
        &mut harness,
        BatchRenameMessage::CounterStep("x".to_string()),
    );
    send(
        &mut harness,
        BatchRenameMessage::Pattern("same".to_string()),
    );
    let notice = harness
        .app
        .strings
        .get("rename.counter_invalid")
        .to_string();
    assert!(harness.has(&notice));
    for label in ["Rename 2 items", "Pattern", "Cancel"] {
        let bounds = harness.bounds(label);
        assert!(
            bounds.y >= 0.0 && bounds.y + bounds.height <= 560.0,
            "{label} is outside: {bounds:?}"
        );
    }
}
