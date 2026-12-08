use std::time::{Duration as Age, SystemTime};

use hoplix_core::{SortKey, SortOrder};
use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, LoadState, Page, TabMessage};
use crate::commands::Action;

// Helpers

fn folder(name: &str) -> String {
    format!("{name}{}", std::path::MAIN_SEPARATOR)
}

fn with_files(name: &str, files: &[&str]) -> Harness {
    let files: Vec<String> = files.iter().map(ToString::to_string).collect();
    Harness::start(name, Layout::Modern, move |root| {
        let names: Vec<&str> = files.iter().map(String::as_str).collect();
        write_files(&root.data(), &names);
    })
}

fn age(path: &Path, seconds: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .expect("opening failed")
        .set_modified(SystemTime::now() - Age::from_secs(seconds))
        .expect("setting the time failed");
}

// Startup

#[test]
fn the_browser_lists_the_test_folder() {
    let mut harness = with_files("startup", &["b.txt", "a.txt", "docs/"]);
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
    assert_eq!(harness.tab().state, LoadState::Ready);
    assert_eq!(harness.names(), ["docs", "a.txt", "b.txt"]);
    assert!(harness.has(&folder("docs")));
    assert!(harness.has("3 items"));
    assert!(harness.has("TXT file"));
}

// Mouse selection

#[test]
fn clicks_select_and_modifiers_extend_the_selection() {
    let mut harness = with_files("select", &["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
    harness.click("a.txt");
    assert_eq!(harness.selected(), ["a.txt"]);
    harness.click_with("c.txt", Modifiers::CTRL);
    assert_eq!(harness.selected(), ["a.txt", "c.txt"]);
    harness.click_with("a.txt", Modifiers::CTRL);
    assert_eq!(harness.selected(), ["c.txt"]);
    harness.click_with("b.txt", Modifiers::SHIFT);
    assert_eq!(harness.selected(), ["a.txt", "b.txt"]);
    harness.click("c.txt");
    harness.click_with("e.txt", Modifiers::SHIFT);
    assert_eq!(harness.selected(), ["c.txt", "d.txt", "e.txt"]);
    harness.click_with("b.txt", Modifiers::SHIFT);
    assert_eq!(harness.selected(), ["b.txt", "c.txt"]);
    harness.click("d.txt");
    assert_eq!(harness.selected(), ["d.txt"]);
    assert!(harness.app.drag.is_none());
    assert!(harness.app.transfers.snapshots().is_empty());
}

#[test]
fn double_clicks_open_folders() {
    let mut harness = with_files("double-click", &["docs/inner.txt", "a.txt"]);
    harness.double_click(&folder("docs"));
    assert_eq!(
        harness.tab().path,
        text_of(&harness.root.data().join("docs"))
    );
    assert_eq!(harness.names(), ["inner.txt"]);
    harness.click("↑");
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
    harness.double_click("a.txt");
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
}

// Keyboard

#[test]
fn keys_select_navigate_and_refresh() {
    let mut harness = with_files("keys", &["docs/inner.txt", "a.txt", "b.txt", "c.txt"]);
    harness.shortcut("a", Modifiers::CTRL);
    assert_eq!(harness.selected(), ["docs", "a.txt", "b.txt", "c.txt"]);

    harness.click("a.txt");
    harness.key(Named::ArrowDown);
    assert_eq!(harness.selected(), ["b.txt"]);
    harness.tap(Key::Named(Named::ArrowDown), Modifiers::SHIFT);
    assert_eq!(harness.selected(), ["b.txt", "c.txt"]);
    harness.tap(Key::Named(Named::ArrowUp), Modifiers::SHIFT);
    harness.tap(Key::Named(Named::ArrowUp), Modifiers::SHIFT);
    assert_eq!(harness.selected(), ["a.txt", "b.txt"]);
    harness.key(Named::Home);
    assert_eq!(harness.selected(), ["docs"]);
    harness.key(Named::End);
    assert_eq!(harness.selected(), ["c.txt"]);

    harness.key(Named::Home);
    harness.key(Named::Enter);
    assert_eq!(
        harness.tab().path,
        text_of(&harness.root.data().join("docs"))
    );
    harness.key(Named::Backspace);
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));

    write_files(&harness.root.data(), &["new.txt"]);
    assert!(!harness.names().contains(&"new.txt".to_string()));
    harness.key(Named::F5);
    assert!(harness.names().contains(&"new.txt".to_string()));
}

#[test]
fn large_folders_build_only_the_rows_in_view() {
    let names: Vec<String> = (0..500)
        .map(|index| format!("file-{index:03}.txt"))
        .collect();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut harness = with_files("large", &files);
    harness.redraw();
    assert!(harness.has("file-000.txt"));
    assert!(!harness.has("file-499.txt"));

    harness.click("file-000.txt");
    harness.key(Named::End);
    harness.redraw();
    assert_eq!(harness.selected(), ["file-499.txt"]);
    assert!(harness.has("file-499.txt"));
    assert!(!harness.has("file-000.txt"));
    let last = harness.bounds("file-499.txt");
    assert!(last.y + last.height <= harness.viewport().height);

    harness.key(Named::Home);
    harness.redraw();
    assert_eq!(harness.selected(), ["file-000.txt"]);
    assert!(harness.has("file-000.txt"));
}

#[test]
fn typing_in_the_path_field_does_not_trigger_shortcuts() {
    let mut harness = with_files("path", &["docs/inner.txt", "a.txt"]);
    let id = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(id));
    harness.click_at(input.center());
    harness.key(Named::Backspace);
    harness.shortcut("a", Modifiers::CTRL);
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
    assert!(harness.selected().is_empty());

    let target = text_of(&harness.root.data().join("docs"));
    harness.shortcut("a", Modifiers::CTRL);
    harness.key(Named::Backspace);
    harness.type_text(&target);
    harness.key(Named::Enter);
    assert_eq!(harness.tab().path, target);
    assert_eq!(harness.names(), ["inner.txt"]);
}

#[test]
fn arrow_keys_scroll_only_when_the_row_leaves_the_view() {
    let names: Vec<String> = (0..200)
        .map(|index| format!("item {index:03}.txt"))
        .collect();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut harness = with_files("scroll", &files);
    harness.redraw();
    let offset = |harness: &Harness| {
        harness
            .tab()
            .viewport
            .map(|viewport| viewport.absolute_offset().y)
    };
    assert_eq!(offset(&harness), Some(0.0));

    for _ in 0..5 {
        harness.key(Named::ArrowDown);
    }
    harness.redraw();
    assert_eq!(offset(&harness), Some(0.0));

    for _ in 0..95 {
        harness.key(Named::ArrowDown);
    }
    harness.redraw();
    assert_eq!(harness.selected(), ["item 099.txt"]);
    let viewport = harness.tab().viewport.expect("the list scrolls");
    let row = viewport.content_bounds().height / 200.0;
    let bottom = viewport.absolute_offset().y + viewport.bounds().height;
    assert!((100.0 * row - bottom).abs() < 1.0);

    harness.key(Named::ArrowUp);
    harness.redraw();
    assert_eq!(offset(&harness), Some(viewport.absolute_offset().y));

    harness.key(Named::Home);
    harness.redraw();
    assert_eq!(offset(&harness), Some(0.0));
}

#[test]
fn a_dialog_keeps_the_scroll_position_of_the_file_list() {
    let names: Vec<String> = (0..200)
        .map(|index| format!("item {index:03}.txt"))
        .collect();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut harness = with_files("dialog-scroll", &files);
    harness.redraw();
    harness.key(Named::End);
    harness.key(Named::End);
    harness.redraw();
    assert_eq!(harness.selected(), ["item 199.txt"]);
    assert!(harness.has("item 199.txt"));
    assert!(!harness.has("item 000.txt"));

    harness.click("New folder");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));
    assert!(harness.has("item 199.txt"));
    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    assert!(harness.has("item 199.txt"));
    assert!(!harness.has("item 000.txt"));
}

// Operations

#[test]
fn f2_renames_the_selected_file() {
    let mut harness = with_files("rename", &["a.txt", "b.txt"]);
    harness.key(Named::F2);
    assert!(harness.app.dialog.is_none());
    harness.click("a.txt");
    harness.key(Named::F2);
    assert!(matches!(harness.app.dialog, Some(Dialog::Rename { .. })));
    assert!(harness.has("Rename “a.txt”"));
    harness.shortcut("a", Modifiers::CTRL);
    harness.type_text("renamed.txt");
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(harness.root.data().join("renamed.txt").is_file());
    assert!(!harness.root.data().join("a.txt").exists());
    assert_eq!(harness.names(), ["b.txt", "renamed.txt"]);
    assert_eq!(harness.selected(), Vec::<String>::new());
}

#[test]
fn renaming_to_an_invalid_name_keeps_the_dialog_open() {
    let mut harness = with_files("rename-invalid", &["a.txt"]);
    harness.click("a.txt");
    harness.click("Rename");
    harness.shortcut("a", Modifiers::CTRL);
    harness.type_text("x/y");
    harness.key(Named::Enter);
    assert!(matches!(harness.app.dialog, Some(Dialog::Rename { .. })));
    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    assert!(harness.root.data().join("a.txt").is_file());
}

#[test]
fn delete_asks_for_confirmation() {
    let mut harness = with_files("delete", &["a.txt", "b.txt", "docs/inner.txt"]);
    harness.click("a.txt");
    harness.key(Named::Delete);
    assert!(harness.has("Delete “a.txt”?"));
    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    assert!(harness.root.data().join("a.txt").is_file());

    harness.click_with(&folder("docs"), Modifiers::CTRL);
    harness.key(Named::Delete);
    assert!(harness.has("Delete 2 items?"));
    assert!(harness.has("The folder and everything in it will be deleted permanently."));
    let buttons = harness.find_all("Delete");
    harness.click_at(buttons.last().expect("no delete button").center());
    assert!(harness.app.dialog.is_none());
    assert!(!harness.root.data().join("a.txt").exists());
    assert!(!harness.root.data().join("docs").exists());
    assert_eq!(harness.names(), ["b.txt"]);
}

#[test]
fn a_failed_delete_refreshes_the_list_and_keeps_the_error() {
    let mut harness = with_files("delete-failed", &["a.txt", "b.txt", "c.txt"]);
    harness.click("a.txt");
    harness.click_with("b.txt", Modifiers::CTRL);
    fs::remove_file(harness.root.data().join("b.txt")).expect("removing failed");
    harness.key(Named::Delete);
    let buttons = harness.find_all("Delete");
    harness.click_at(buttons.last().expect("no delete button").center());
    assert!(!harness.root.data().join("a.txt").exists());
    assert_eq!(harness.names(), ["c.txt"]);
    assert_eq!(harness.tab().state, LoadState::Ready);
    assert!(harness.app.notice.is_some());
}

#[test]
fn clicking_outside_keeps_dialogs_whose_cancelling_has_consequences() {
    let mut harness = with_files("dialog-outside-kept", &["a.txt"]);
    let host_key = Dialog::HostKey {
        fingerprint: "SHA256:demo".to_string(),
        certificate: false,
        host: "files.example.test".to_string(),
        jump: false,
        relay: false,
        address: hoplix_core::HostAddress::new("files.example.test", 22),
        upload: None,
    };
    harness.app.dialog = Some(host_key.clone());
    harness.click_at(Point::new(10.0, 990.0));
    assert_eq!(harness.app.dialog, Some(host_key));

    let busy = Dialog::MasterPassword {
        mode: crate::app::MasterMode::Unlock,
        password: crate::secret_text::SecretText::default(),
        confirm: crate::secret_text::SecretText::default(),
        error: None,
        busy: true,
    };
    harness.app.dialog = Some(busy.clone());
    harness.click_at(Point::new(10.0, 990.0));
    assert_eq!(harness.app.dialog, Some(busy));
}

#[test]
fn clicking_outside_a_dialog_cancels_it() {
    let mut harness = with_files("dialog-outside", &["a.txt"]);
    harness.click("New folder");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));
    harness.type_text("created");
    harness.click_at(Point::new(10.0, 990.0));
    assert!(harness.app.dialog.is_none());
    assert!(!harness.root.data().join("created").exists());

    harness.click("New folder");
    harness.type_text("created");
    harness.click("Create");
    assert!(harness.root.data().join("created").is_dir());
    assert_eq!(harness.names(), ["created", "a.txt"]);
}

#[test]
fn tab_keeps_the_focus_inside_an_open_dialog() {
    let mut harness = with_files("dialog-tab", &["a.txt"]);
    let path = harness.tab().path_input.clone();
    harness.click("New folder");
    harness.type_text("new");
    for _ in 0..3 {
        harness.key(Named::Tab);
        harness.type_text("x");
    }
    assert_eq!(harness.tab().path_input, path);
    let name = match &harness.app.dialog {
        Some(Dialog::NewFolder { name, .. }) => name.clone(),
        other => panic!("the dialog closed: {other:?}"),
    };
    assert!(name.starts_with("new"), "{name:?}");
}

#[test]
fn unknown_paths_show_an_error_and_keep_the_listing() {
    let mut harness = with_files("missing-path", &["a.txt"]);
    let id = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(id));
    let missing = text_of(&harness.root.data().join("missing"));
    harness.fill_at(input.center(), &missing);
    harness.key(Named::Enter);
    assert!(matches!(harness.tab().state, LoadState::Failed(_)));
    assert!(harness.contains("The path does not exist"));
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
    assert_eq!(harness.tab().path_input, text_of(&harness.root.data()));
    assert_eq!(harness.names(), ["a.txt"]);
    harness.click(crate::ui::REFRESH_LABEL);
    assert_eq!(harness.tab().state, LoadState::Ready);
}

#[test]
fn quoted_paths_in_the_path_field_list_the_folder() {
    let mut harness = with_files("quoted-path", &["docs/inner.txt", "a.txt"]);
    let id = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(id));
    let target = text_of(&harness.root.data().join("docs"));
    harness.fill_at(input.center(), &format!(" \"{target}\" "));
    harness.key(Named::Enter);
    assert_eq!(harness.tab().state, LoadState::Ready);
    assert_eq!(harness.tab().path, target);
    assert_eq!(harness.names(), ["inner.txt"]);
}

#[test]
fn enter_confirms_the_delete_dialog() {
    let mut harness = with_files("delete-enter", &["a.txt", "b.txt"]);
    harness.click("b.txt");
    harness.click("Delete");
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.names(), ["a.txt"]);
}

#[test]
fn file_dialogs_act_in_the_folder_they_were_opened_in() {
    let mut harness = with_files("dialog-folder", &["a.txt", "old/a.txt", "old/b.txt"]);
    let id = harness.tab().id;
    let root = harness.root.data();
    let old = root.join("old");

    // Each time, a listing that arrives while the dialog is open moves the tab to the parent.
    harness.double_click(&folder("old"));
    harness.click("a.txt");
    harness.key(Named::Delete);
    assert!(harness.has("Delete “a.txt”?"));
    harness.send(Message::Tab(id, TabMessage::Up));
    assert_eq!(harness.tab().path, text_of(&root));
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(!old.join("a.txt").exists());
    assert!(root.join("a.txt").is_file());

    harness.double_click(&folder("old"));
    harness.click("b.txt");
    harness.key(Named::F2);
    harness.shortcut("a", Modifiers::CTRL);
    harness.type_text("a.txt");
    harness.send(Message::Tab(id, TabMessage::Up));
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(old.join("a.txt").is_file());
    assert!(!old.join("b.txt").exists());
    assert!(!root.join("b.txt").exists());

    harness.double_click(&folder("old"));
    harness.click("New folder");
    harness.type_text("new");
    harness.send(Message::Tab(id, TabMessage::Up));
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(old.join("new").is_dir());
    assert!(!root.join("new").exists());
}

#[test]
fn mouse_side_buttons_wait_while_a_dialog_is_open() {
    let mut harness = with_files("dialog-mouse-back", &["a.txt", "docs/a.txt"]);
    let docs = text_of(&harness.root.data().join("docs"));
    let back = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Back));
    harness.double_click(&folder("docs"));
    harness.click("a.txt");
    harness.key(Named::Delete);
    harness.event(back.clone());
    assert_eq!(harness.tab().path, docs);
    assert!(harness.has("Delete “a.txt”?"));

    harness.key(Named::Escape);
    harness.event(back);
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
}

#[test]
fn entry_actions_wait_until_the_next_folder_is_listed() {
    let mut harness = with_files("dialog-loading", &["a.txt", "docs/a.txt"]);
    let id = harness.tab().id;
    harness.click("a.txt");
    // The listing is held back, as on a slow server, so the old rows stay selectable.
    let _listing = harness.app.update(Message::Tab(id, TabMessage::Open(0)));
    assert_eq!(harness.tab().state, LoadState::Loading);
    assert_eq!(harness.selected(), ["a.txt"]);
    for key in [Named::Delete, Named::F2, Named::F4] {
        harness.key(key);
        assert!(harness.app.dialog.is_none(), "{key:?} opened a dialog");
    }
    harness.send(Message::RunAction(Action::NewFolder));
    assert!(harness.app.dialog.is_none());
    assert!(
        harness
            .opened
            .lock()
            .expect("the opener list is poisoned")
            .is_empty()
    );
    assert!(harness.root.data().join("a.txt").is_file());
}

// Sorting

#[test]
fn column_headers_sort_the_list() {
    let mut harness = Harness::start("sort", Layout::Modern, |root| {
        write_files(&root.data(), &["b.txt", "a.txt", "c.txt"]);
        fs::write(root.data().join("b.txt"), "a much longer file").expect("writing failed");
        age(&root.data().join("a.txt"), 300);
        age(&root.data().join("b.txt"), 100);
        age(&root.data().join("c.txt"), 200);
    });
    assert_eq!(harness.names(), ["a.txt", "b.txt", "c.txt"]);
    harness.click("Name ▲");
    assert_eq!(harness.tab().sort_order, SortOrder::Descending);
    assert_eq!(harness.names(), ["c.txt", "b.txt", "a.txt"]);

    harness.click("Modified");
    assert_eq!(harness.tab().sort_key, SortKey::Modified);
    assert_eq!(harness.names(), ["a.txt", "c.txt", "b.txt"]);
    harness.click("Modified ▲");
    assert_eq!(harness.names(), ["b.txt", "c.txt", "a.txt"]);
    assert!(harness.has("Modified ▼"));

    harness.click("Size");
    assert_eq!(harness.tab().sort_key, SortKey::Size);
    assert_eq!(harness.names().last().map(String::as_str), Some("b.txt"));
}

// Tabs

#[test]
fn shortcuts_open_cycle_and_close_tabs() {
    let mut harness = with_files("tabs", &["a.txt"]);
    harness.shortcut("t", Modifiers::CTRL);
    assert_eq!(harness.app.panes[0].tabs.len(), 2);
    assert_eq!(harness.app.panes[0].active, 1);
    assert_eq!(harness.tab().path, text_of(&harness.root.data()));
    harness.tap(Key::Named(Named::Tab), Modifiers::CTRL);
    assert_eq!(harness.app.panes[0].active, 0);
    harness.tap(Key::Named(Named::Tab), Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(harness.app.panes[0].active, 1);
    harness.shortcut("w", Modifiers::CTRL);
    assert_eq!(harness.app.panes[0].tabs.len(), 1);

    harness.click("+");
    assert_eq!(harness.app.panes[0].tabs.len(), 2);
    harness.click_nth("data", 0);
    assert_eq!(harness.app.panes[0].active, 0);
    harness.click_nth("×", 1);
    assert_eq!(harness.app.panes[0].tabs.len(), 1);
    harness.click("×");
    assert!(harness.app.panes[0].tabs.is_empty());
    assert!(harness.has("No tabs are open."));
    harness.shortcut("w", Modifiers::CTRL);
    harness.shortcut("t", Modifiers::CTRL);
    assert_eq!(harness.app.panes[0].tabs.len(), 1);
}

#[test]
fn the_classic_layout_shows_two_panes() {
    let mut harness = Harness::start("classic", Layout::Classic, |root| {
        write_files(&root.data(), &["a.txt"]);
    });
    assert_eq!(harness.app.panes.len(), 2);
    assert_eq!(harness.find_all("a.txt").len(), 2);
    assert!(harness.has("Copy to other side →"));
    assert!(harness.has("← Copy to other side"));
    let right = harness.find_all("a.txt")[1];
    harness.click_at(right.center());
    assert_eq!(harness.app.focused_pane, 1);
    harness.shortcut("t", Modifiers::CTRL);
    assert_eq!(harness.app.panes[1].tabs.len(), 2);
    assert_eq!(harness.app.panes[0].tabs.len(), 1);
    assert_eq!(harness.app.page, Page::Browser);
}

// Action row

const ACTION_LINE: f32 = FONT_SIZE * LINE_HEIGHT + 0.5;
const PATH_MIN_WIDTH: f32 = 200.0;
const OUTER_PADDING: f32 = 8.0;
const PANE_SPACING: f32 = 8.0;

fn action_labels(language: &str) -> [&'static str; 12] {
    if language == "de" {
        [
            "←",
            "→",
            "↑",
            crate::ui::REFRESH_LABEL,
            "Neuer Ordner",
            "Umbenennen",
            "Löschen",
            "Bearbeiten",
            "Vorschau (F3)",
            "Zur anderen Seite kopieren →",
            "← Zur anderen Seite kopieren",
            "Kopieren nach …",
        ]
    } else {
        [
            "←",
            "→",
            "↑",
            crate::ui::REFRESH_LABEL,
            "New folder",
            "Rename",
            "Delete",
            "Edit",
            "Preview (F3)",
            "Copy to other side →",
            "← Copy to other side",
            "Copy to…",
        ]
    }
}

fn browser_in(name: &str, layout: Layout, language: &str) -> Harness {
    let language = language.to_string();
    Harness::start(name, layout, move |root| {
        Settings {
            language: Some(language),
            layout,
            ..Settings::default()
        }
        .save(&root.config())
        .expect("saving the settings failed");
        write_files(&root.data(), &["a.txt", "docs/"]);
    })
}

fn assert_actions_fit(harness: &mut Harness, labels: &[&str], case: &str) {
    let width = harness.viewport.width;
    let count = harness.app.panes.len();
    let pane_width =
        (width - 2.0 * OUTER_PADDING - PANE_SPACING * (count - 1) as f32) / count as f32;
    let mut found: Vec<Vec<Rectangle>> = vec![Vec::new(); count];
    for label in labels {
        for (bounds, visible) in harness.find_texts(label) {
            let visible = visible.unwrap_or_else(|| panic!("{case}: {label:?} is hidden"));
            assert!(
                visible.width + 0.5 >= bounds.width && visible.height + 0.5 >= bounds.height,
                "{case}: {label:?} is cut off: {visible:?} of {bounds:?}"
            );
            assert!(
                bounds.height <= ACTION_LINE,
                "{case}: {label:?} wraps: {bounds:?}"
            );
            let pane = ((bounds.x - OUTER_PADDING) / (pane_width + PANE_SPACING)) as usize;
            let left = OUTER_PADDING + pane as f32 * (pane_width + PANE_SPACING);
            assert!(
                bounds.x >= left && bounds.x + bounds.width <= left + pane_width,
                "{case}: {label:?} leaves pane {pane}: {bounds:?}"
            );
            assert!(
                found[pane]
                    .iter()
                    .all(|other| other.intersection(&bounds).is_none()),
                "{case}: {label:?} overlaps another action"
            );
            found[pane].push(bounds);
        }
    }
    let overflows = harness.find_all(crate::ui::OVERFLOW_LABEL);
    for (pane, actions) in found.iter().enumerate() {
        let left = OUTER_PADDING + pane as f32 * (pane_width + PANE_SPACING);
        let overflow = overflows.iter().any(|bounds| {
            bounds.y > ACTION_LINE * 2.0 && bounds.x >= left && bounds.x < left + pane_width
        });
        let minimum = if overflow { 7 } else { 9 };
        assert!(
            actions.len() >= minimum,
            "{case}: pane {pane} shows {actions:?}"
        );
        let tab = harness.app.panes[pane].active_tab().expect("no tab").id;
        let path = harness.input_bounds(&crate::ui::path_input_id(tab));
        assert!(
            path.width >= PATH_MIN_WIDTH,
            "{case}: the path field of pane {pane} is too narrow: {path:?}"
        );
        assert!(
            path.x >= left && path.x + path.width <= left + pane_width,
            "{case}: the path field leaves pane {pane}: {path:?}"
        );
        assert!(
            actions
                .iter()
                .all(|action| action.intersection(&path).is_none()),
            "{case}: the path field overlaps a button in pane {pane}"
        );
    }
}

#[test]
fn the_action_row_fits_its_pane_in_all_layouts_and_languages() {
    for language in ["en", "de"] {
        let labels = action_labels(language);
        for layout in [Layout::Classic, Layout::Modern] {
            for size in [
                Size::new(760.0, 560.0),
                Size::new(1000.0, 700.0),
                Size::new(1500.0, 950.0),
            ] {
                let case = format!("{language}-{layout:?}-{}", size.width);
                let mut harness = browser_in(&format!("actions-{case}"), layout, language);
                harness.resize(size);
                assert_actions_fit(&mut harness, &labels, &case);
                harness.key(Named::F3);
                assert_actions_fit(&mut harness, &labels, &case);
            }
        }
    }
}
