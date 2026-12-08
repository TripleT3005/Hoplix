use hoplix_core::{JobStatus, Site, SiteList};
use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, MenuId, SiteSelection};
use crate::context_menu::ContextTarget;

// Helpers

fn with_files(name: &str, layout: Layout, files: &[&str]) -> Harness {
    let files: Vec<String> = files.iter().map(ToString::to_string).collect();
    Harness::start(name, layout, move |root| {
        let names: Vec<&str> = files.iter().map(String::as_str).collect();
        write_files(&root.data(), &names);
        write_files(&root.remote(), &["target/"]);
    })
}

fn modern(name: &str) -> Harness {
    with_files(name, Layout::Modern, &["a.txt", "b.txt", "c.txt", "docs/"])
}

fn target(harness: &Harness) -> Option<ContextTarget> {
    harness.app.context_target()
}

fn menu_item(harness: &mut Harness, label: &str) -> Rectangle {
    *harness
        .find_all(label)
        .last()
        .unwrap_or_else(|| panic!("{label:?} is not in the menu"))
}

fn choose(harness: &mut Harness, label: &str) {
    let bounds = menu_item(harness, label);
    harness.click_at(bounds.center());
}

fn empty_space(harness: &mut Harness) -> Point {
    let last = harness.bounds("c.txt");
    Point::new(last.center_x(), last.y + 200.0)
}

fn inside(harness: &Harness, bounds: Rectangle) -> bool {
    let size = harness.viewport();
    bounds.x >= 0.0
        && bounds.y >= 0.0
        && bounds.x + bounds.width <= size.width
        && bounds.y + bounds.height <= size.height
}

// The dialog without its folder, which lies in the own test folder of each harness.
fn dialog_in_test_folder(harness: &Harness) -> Option<Dialog> {
    let mut dialog = harness.app.dialog.clone();
    if let Some(Dialog::Rename { directory, .. } | Dialog::Delete { directory, .. }) = &mut dialog {
        assert_eq!(*directory, text_of(&harness.root.data()));
        directory.clear();
    }
    dialog
}

fn finished(app: &Hoplix) -> bool {
    !app.transfer_jobs.is_empty() && app.transfer_jobs.iter().all(|job| job.status.is_finished())
}

// Opening

#[test]
fn a_right_click_selects_the_row_and_opens_the_menu() {
    let mut harness = modern("context-select");
    harness.click("a.txt");
    harness.right_click("b.txt");
    assert_eq!(harness.selected(), ["b.txt"]);
    let id = harness.tab().id;
    assert_eq!(target(&harness), Some(ContextTarget::Entries(id)));
    for text in [
        "Open",
        "F4",
        "F3",
        "F2",
        "Del",
        "Copy path",
        "Ctrl+Shift+C",
        "Alt+Enter",
    ] {
        assert!(harness.has(text), "{text} missing");
    }
    assert!(!harness.has("Open folder"));
    assert!(harness.app.drag.is_none());

    harness.right_click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    assert_eq!(harness.selected(), ["docs"]);
    assert!(harness.has("Open folder"));
    assert!(!harness.has("F4"));
}

#[test]
fn a_right_click_inside_the_selection_keeps_it() {
    let mut harness = modern("context-multi");
    harness.click("a.txt");
    harness.click_with("c.txt", Modifiers::CTRL);
    harness.right_click("c.txt");
    assert_eq!(harness.selected(), ["a.txt", "c.txt"]);
    choose(&mut harness, "Delete");
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Delete { names, .. }) if names == &["a.txt", "c.txt"]
    ));
    assert_eq!(harness.app.menu, None);
}

#[test]
fn a_right_click_on_empty_space_shows_folder_actions() {
    let mut harness = modern("context-folder");
    harness.click("a.txt");
    let position = empty_space(&mut harness);
    harness.right_click_at(position);
    let id = harness.tab().id;
    assert_eq!(target(&harness), Some(ContextTarget::Folder(id)));
    assert!(harness.selected().is_empty());
    assert!(harness.has("F5"));
    assert!(!harness.has("F2"));
    choose(&mut harness, "New folder");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));
}

// Actions

#[test]
fn menu_entries_do_the_same_as_the_toolbar() {
    for label in ["Rename", "Delete", "Edit"] {
        let mut toolbar = modern(&format!("context-same-toolbar-{label}"));
        toolbar.click("b.txt");
        toolbar.click(label);
        let mut menu = modern(&format!("context-same-menu-{label}"));
        menu.right_click("b.txt");
        choose(&mut menu, label);
        assert!(menu.app.dialog.is_some() || label == "Edit", "{label}");
        assert_eq!(
            dialog_in_test_folder(&menu),
            dialog_in_test_folder(&toolbar),
            "{label}"
        );
        assert_eq!(
            menu.opened.lock().expect("opened").len(),
            toolbar.opened.lock().expect("opened").len(),
            "{label}"
        );
    }

    let mut harness = modern("context-actions");
    harness.right_click("b.txt");
    choose(&mut harness, "Preview");
    assert!(harness.app.preview.open);
    harness.right_click("b.txt");
    assert!(harness.has("✓ Preview"));
    choose(&mut harness, "Copy path");
    assert_eq!(
        harness.clipboard.last().map(String::as_str),
        Some(text_of(&harness.root.data().join("b.txt")).as_str())
    );
    harness.right_click("b.txt");
    choose(&mut harness, "Properties");
    assert!(matches!(harness.app.dialog, Some(Dialog::Properties(_))));
    harness.key(Named::Escape);

    let folder = format!("docs{}", std::path::MAIN_SEPARATOR);
    harness.right_click(&folder);
    choose(&mut harness, "Open folder");
    assert_eq!(
        harness.tab().path,
        text_of(&harness.root.data().join("docs"))
    );
}

#[test]
fn classic_copies_to_the_other_side() {
    let mut harness = with_files("context-classic", Layout::Classic, &["a.txt"]);
    let folder = text_of(&harness.root.remote().join("target"));
    let right = harness.app.panes[1].tabs[0].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(right));
    harness.fill_at(input.center(), &folder);
    harness.key(Named::Enter);
    let left = harness.find_all("a.txt")[0];
    harness.right_click_at(left.center());
    assert!(harness.has("Copy to other side"));
    choose(&mut harness, "Copy to other side");
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
    harness.drive_transfers_until(finished);
    assert!(harness.root.remote().join("target").join("a.txt").exists());

    harness.redraw();
    let row = harness.bounds("a.txt");
    let rows = harness.find_all("a.txt");
    let job_row = *rows.last().expect("no transfer row");
    assert!(job_row.y > row.y);
    harness.right_click_at(job_row.center());
    let job = harness.app.transfer_jobs[0].id;
    assert_eq!(target(&harness), Some(ContextTarget::Transfer(job)));
    choose(&mut harness, "Open target folder");
    assert_eq!(harness.app.focused_pane, 1);
    assert_eq!(harness.tab().path, folder);
    harness.right_click_at(job_row.center());
    choose(&mut harness, "Remove");
    assert!(
        harness
            .app
            .transfer_jobs
            .iter()
            .all(|job| job.status != JobStatus::Completed)
    );
}

#[test]
fn a_tab_with_the_folder_of_the_other_side_is_not_listed_again() {
    let mut harness = with_files("context-other-side", Layout::Classic, &["a.txt"]);
    let folder = text_of(&harness.root.remote().join("target"));
    let source = harness.app.panes[0].tabs[0].id;
    let right = harness.app.panes[1].tabs[0].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(right));
    harness.fill_at(input.center(), &folder);
    harness.key(Named::Enter);
    harness.send(Message::NewTab(0));
    let extra = harness.app.panes[0].tabs[1].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(extra));
    harness.fill_at(input.center(), &folder);
    harness.key(Named::Enter);
    assert_eq!(harness.tab().path, folder);
    harness.send(Message::SelectTab(source));
    let row = harness.find_all("a.txt")[0];
    harness.right_click_at(row.center());
    assert!(harness.has("Copy to other side"));
    assert!(!harness.has("Copy to target"));
}

// Closing

#[test]
fn escape_and_outside_clicks_close_the_menu() {
    let mut harness = modern("context-close");
    harness.right_click("a.txt");
    assert!(target(&harness).is_some());
    harness.key(Named::Escape);
    assert_eq!(harness.app.menu, None);
    assert!(harness.app.dialog.is_none());

    harness.right_click("a.txt");
    assert!(target(&harness).is_some());
    harness.click_at(Point::new(5.0, 5.0));
    assert_eq!(harness.app.menu, None);
}

// Keyboard

#[test]
fn shift_f10_and_the_menu_key_open_the_menu_at_the_selection() {
    let mut harness = modern("context-keys");
    harness.click("b.txt");
    harness.redraw();
    harness.tap(Key::Named(Named::F10), Modifiers::SHIFT);
    let id = harness.tab().id;
    assert_eq!(target(&harness), Some(ContextTarget::Entries(id)));
    let row = harness.bounds("b.txt");
    let position = harness.app.context.position;
    assert!(
        (position.y - (row.y + row.height)).abs() < row.height,
        "{position:?} {row:?}"
    );
    assert_eq!(harness.app.context.highlighted, Some(0));
    harness.key(Named::ArrowDown);
    harness.key(Named::ArrowUp);
    harness.key(Named::ArrowUp);
    harness.key(Named::ArrowDown);
    harness.key(Named::Enter);
    assert_eq!(harness.app.menu, None);
    assert_eq!(harness.opened.lock().expect("opened").len(), 1);

    harness.key(Named::ContextMenu);
    assert_eq!(target(&harness), Some(ContextTarget::Entries(id)));
    harness.key(Named::Escape);
    assert_eq!(harness.app.menu, None);
}

// Placement

#[test]
fn the_menu_stays_inside_the_window() {
    let names: Vec<String> = (0..40).map(|index| format!("file{index:02}.txt")).collect();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut harness = with_files("context-edges", Layout::Modern, &files);
    for size in [Size::new(760.0, 560.0), Size::new(1280.0, 860.0)] {
        harness.resize(size);
        let lowest = names
            .iter()
            .filter_map(|name| {
                harness
                    .find_all(name)
                    .first()
                    .copied()
                    .filter(|bounds| inside(&harness, *bounds) && bounds.y + 60.0 < size.height)
            })
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .expect("no visible row");
        for x in [lowest.x + 4.0, size.width - 40.0] {
            harness.right_click_at(Point::new(x, lowest.center_y()));
            assert!(matches!(target(&harness), Some(ContextTarget::Entries(_))));
            for text in [
                "Open",
                "Copy path",
                "Ctrl+Shift+C",
                "Properties",
                "Alt+Enter",
            ] {
                let bounds = menu_item(&mut harness, text);
                assert!(inside(&harness, bounds), "{text} {bounds:?} at {size:?}");
            }
            let open = menu_item(&mut harness, "Open");
            assert!(open.y < lowest.y, "the menu did not open upwards");
            harness.key(Named::Escape);
        }
    }
}

// Search results

#[test]
fn search_results_offer_reveal_and_copy() {
    let mut harness = with_files("context-search", Layout::Modern, &["docs/old/report.txt"]);
    harness.tap(
        Key::Character("f".into()),
        Modifiers::CTRL | Modifiers::SHIFT,
    );
    harness.type_text("report");
    harness.key(Named::Enter);
    assert!(harness.tab().search.is_some());
    harness.right_click("report.txt");
    let id = harness.tab().id;
    assert_eq!(target(&harness), Some(ContextTarget::Result(id)));
    assert!(harness.app.drag.is_none());
    choose(&mut harness, "Show in folder");
    assert!(harness.tab().search.is_none());
    assert_eq!(
        harness.tab().path,
        text_of(&harness.root.data().join("docs").join("old"))
    );
    assert_eq!(harness.selected(), ["report.txt"]);
}

// Palette

#[test]
fn the_palette_opens_the_site_editor() {
    let mut harness = Harness::start("context-palette", Layout::Modern, |root| {
        let mut list = SiteList::default();
        list.upsert(Site {
            host: "backup.example.test".to_string(),
            username: "demo".to_string(),
            ..Site::new("Backup server")
        });
        list.save(&root.config()).expect("saving the sites failed");
    });
    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("edit site backup");
    assert!(harness.has("Edit site: Backup server"));
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Sites);
    let id = harness.app.sites.sites[0].id.clone();
    assert_eq!(harness.app.site_selection, Some(SiteSelection::Site(id)));
    assert_eq!(
        harness
            .app
            .site_form
            .as_ref()
            .map(|form| form.name.as_str()),
        Some("Backup server")
    );
    assert_eq!(harness.app.menu, None::<MenuId>);
}
