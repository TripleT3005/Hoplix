use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, MenuId};
use crate::commands::Action;

// Constants

const NARROW: Size = Size::new(640.0, 520.0);
const MEDIUM: Size = Size::new(760.0, 560.0);
const NORMAL: Size = Size::new(1280.0, 860.0);
const LOW: Size = Size::new(760.0, 528.0);
const TOP_BAR_HEIGHT: f32 = 48.0;
const HISTORY: &str = "[transfer]\nfinished = 1773579600\ndirection = local\nsource = demo/a.txt\ntarget = demo/target/a.txt\nsize = 5\nduration_ms = 10\nresult = done\n";

// Helpers

fn start(name: &str, layout: Layout, language: &str) -> Harness {
    let language = language.to_string();
    let mut harness = Harness::start(name, layout, move |root| {
        Settings {
            language: Some(language),
            layout,
            ..Settings::default()
        }
        .save(&root.config())
        .expect("saving the settings failed");
        write_files(
            &root.data(),
            &[
                "a.txt",
                "b.txt",
                "c.txt",
                "d.txt",
                "e.txt",
                "docs/inner.txt",
                "target/",
            ],
        );
        std::fs::write(root.config().join("history.conf"), HISTORY)
            .expect("writing the history failed");
    });
    if layout == Layout::Classic {
        let target = text_of(&harness.root.data().join("target"));
        let right = harness.app.panes[1].tabs[0].id;
        let input = harness.input_bounds(&crate::ui::path_input_id(right));
        harness.fill_at(input.center(), &target);
        harness.key(Named::Enter);
        assert_eq!(harness.app.panes[1].tabs[0].path, target);
    }
    harness
}

fn copy_to_other_side(harness: &mut Harness, label: &str) {
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    if !harness.has(label) {
        open_pane_menu(harness);
    }
    harness.click(label);
}

fn top_overflow(harness: &mut Harness) -> Option<Rectangle> {
    harness
        .find_all(crate::ui::OVERFLOW_LABEL)
        .into_iter()
        .find(|bounds| bounds.y < TOP_BAR_HEIGHT)
}

fn click_top_overflow(harness: &mut Harness) {
    let button = top_overflow(harness).expect("no top bar menu");
    harness.click_at(button.center());
}

fn overflow_buttons(harness: &mut Harness) -> Vec<Rectangle> {
    let mut found = harness.find_all(crate::ui::OVERFLOW_LABEL);
    found.retain(|bounds| bounds.y > TOP_BAR_HEIGHT);
    found.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    found
}

fn open_pane_menu(harness: &mut Harness) {
    let button = *overflow_buttons(harness)
        .first()
        .unwrap_or_else(|| panic!("no pane menu in {:?}", harness.texts()));
    harness.click_at(button.center());
}

fn open_transfer_menu(harness: &mut Harness) {
    let button = *overflow_buttons(harness)
        .last()
        .unwrap_or_else(|| panic!("no transfer menu in {:?}", harness.texts()));
    harness.click_at(button.center());
    assert_eq!(harness.app.menu, Some(MenuId::Transfers));
}

fn visible_rows(harness: &mut Harness) -> usize {
    let separator = std::path::MAIN_SEPARATOR;
    ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        .into_iter()
        .map(str::to_string)
        .chain(["docs", "target"].map(|name| format!("{name}{separator}")))
        .filter(|name| {
            harness
                .find_texts(name)
                .first()
                .is_some_and(|(bounds, visible)| {
                    visible.is_some_and(|visible| visible.height + 0.5 >= bounds.height)
                })
        })
        .count()
}

fn finished(app: &Hoplix) -> bool {
    !app.transfer_jobs.is_empty() && app.transfer_jobs.iter().all(|job| job.status.is_finished())
}

fn assert_fully_visible(harness: &mut Harness, label: &str, case: &str) -> Rectangle {
    let found = harness.find_texts(label);
    let (bounds, visible) = found
        .first()
        .copied()
        .unwrap_or_else(|| panic!("{case}: {label:?} not found in {:?}", harness.texts()));
    let visible = visible.unwrap_or_else(|| panic!("{case}: {label:?} is hidden"));
    assert!(
        visible.width + 0.5 >= bounds.width && visible.height + 0.5 >= bounds.height,
        "{case}: {label:?} is cut off: {visible:?} of {bounds:?}"
    );
    assert!(
        bounds.x >= 0.0 && bounds.x + bounds.width <= harness.viewport.width + 0.5,
        "{case}: {label:?} leaves the window: {bounds:?}"
    );
    bounds
}

// Top bar

#[test]
fn the_top_bar_has_no_app_name_and_fits_every_width() {
    for language in ["en", "de"] {
        let labels: [&str; 4] = if language == "de" {
            ["Verbinden", "Server", "Einstellungen", "Befehle"]
        } else {
            ["Connect", "Sites", "Settings", "Commands"]
        };
        for layout in [Layout::Modern, Layout::Classic] {
            for size in [NARROW, MEDIUM, NORMAL] {
                let case = format!("{language}-{layout:?}-{}", size.width);
                let mut harness = start(&format!("top-bar-{case}"), layout, language);
                harness.resize(size);
                assert!(!harness.has("Hoplix"), "{case}: the app name is shown");
                assert_fully_visible(&mut harness, labels[0], &case);
                let overflow = top_overflow(&mut harness).is_some();
                for label in &labels[1..] {
                    if harness.has(label) {
                        assert_fully_visible(&mut harness, label, &case);
                    } else {
                        assert!(overflow, "{case}: {label:?} is neither shown nor in a menu");
                    }
                }
                if size == NORMAL {
                    assert!(!overflow, "{case}: the overflow menu is shown");
                }
                if overflow {
                    assert!(top_overflow(&mut harness).is_some());
                    click_top_overflow(&mut harness);
                    assert_eq!(harness.app.menu, Some(MenuId::TopBar));
                    for label in &labels[1..] {
                        assert_fully_visible(&mut harness, label, &case);
                    }
                }
            }
        }
    }
}

#[test]
fn the_overflow_menu_runs_its_actions_and_closes() {
    let mut harness = start("top-bar-overflow", Layout::Modern, "en");
    harness.resize(Size::new(560.0, 520.0));
    assert!(!harness.has("Commands"));
    click_top_overflow(&mut harness);
    harness.click("Commands");
    assert!(harness.app.menu.is_none());
    assert!(harness.app.palette.is_some());
    harness.key(Named::Escape);
    assert!(harness.app.palette.is_none());

    click_top_overflow(&mut harness);
    assert!(harness.has("Commands"));
    harness.key(Named::Escape);
    assert!(harness.app.menu.is_none());
    assert!(!harness.has("Commands"));

    click_top_overflow(&mut harness);
    let entry = harness.bounds("a.txt");
    harness.click_at(entry.center());
    assert!(harness.app.menu.is_none());

    harness.resize(Size::new(480.0, 520.0));
    click_top_overflow(&mut harness);
    harness.click("Settings");
    assert_eq!(harness.app.page, Page::Settings);
    assert!(harness.app.menu.is_none());
    assert!(harness.has("Back"));
    harness.click("Back");
    assert_eq!(harness.app.page, Page::Browser);
}

// Toolbar

#[test]
fn the_up_button_is_an_arrow_with_its_shortcut_in_the_tooltip() {
    let mut harness = start("up-arrow", Layout::Modern, "en");
    let root = text_of(&harness.root.data());
    assert!(!harness.has("Up"));
    let tooltip =
        |app: &Hoplix, key: &str, action| app.with_shortcut(app.strings.get(key), &action);
    assert_eq!(
        tooltip(&harness.app, "browser.up.tooltip", Action::Up),
        "Up (Alt+↑)"
    );
    harness.double_click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    assert_ne!(harness.tab().path, root);
    harness.click(crate::ui::UP_LABEL);
    assert_eq!(harness.tab().path, root);

    harness.double_click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    harness.tap(Key::Named(Named::ArrowUp), Modifiers::ALT);
    assert_eq!(harness.tab().path, root);

    harness.app.strings = crate::i18n::load("de");
    assert_eq!(
        tooltip(&harness.app, "browser.up.tooltip", Action::Up),
        "Nach oben (Alt+↑)"
    );
    assert_eq!(
        tooltip(&harness.app, "bookmarks.tooltip", Action::AddBookmark),
        "Lesezeichen (Strg+B)"
    );
}

#[test]
fn the_refresh_button_is_a_symbol_with_its_shortcut_in_the_tooltip() {
    for (language, tooltip) in [("en", "Refresh (F5)"), ("de", "Aktualisieren (F5)")] {
        let mut harness = start(&format!("refresh-{language}"), Layout::Modern, language);
        std::fs::write(harness.root.data().join("later.txt"), "later").expect("writing failed");
        assert!(!harness.names().contains(&"later.txt".to_string()));
        assert_eq!(
            harness
                .app
                .with_shortcut(harness.app.strings.get("browser.refresh"), &Action::Refresh),
            tooltip
        );
        harness.click(crate::ui::REFRESH_LABEL);
        assert!(harness.names().contains(&"later.txt".to_string()));
    }
}

#[test]
fn the_bookmark_menu_is_as_wide_as_its_entries() {
    for (language, add, edit) in [
        ("en", "Bookmark this folder", "Edit bookmarks…"),
        (
            "de",
            "Lesezeichen für diesen Ordner",
            "Lesezeichen bearbeiten …",
        ),
    ] {
        for layout in [Layout::Modern, Layout::Classic] {
            let case = format!("{language}-{layout:?}");
            let mut harness = start(&format!("bookmark-menu-{case}"), layout, language);
            harness.resize(MEDIUM);
            let star = assert_fully_visible(&mut harness, "☆", &case);
            harness.click_nth("☆", 0);
            let entry = assert_fully_visible(&mut harness, add, &case);
            assert!(
                entry.width > star.width * 3.0,
                "{case}: the menu is too narrow"
            );
            assert_fully_visible(&mut harness, edit, &case);
            harness.click(add);
            assert!(harness.app.menu.is_none());
            assert!(harness.has("★"));

            let marker = if harness.has("☆") { "☆" } else { "★" };
            harness.click_nth(marker, 0);
            harness.click(edit);
            assert!(matches!(harness.app.dialog, Some(Dialog::Bookmarks(_))));
            assert!(harness.app.menu.is_none());
        }
    }
}

// Transfers

#[test]
fn the_transfer_summary_counts_finished_transfers() {
    let mut harness = start("summary-en", Layout::Classic, "en");
    copy_to_other_side(&mut harness, "Copy to other side →");
    assert!(harness.contains("0 running, 1 waiting, 0 done"));
    harness.drive_transfers_until(finished);
    assert!(harness.contains("0 running, 0 waiting, 1 done"));
    harness.click("▾ Transfers");
    assert!(!harness.app.transfer_panel_open);
    assert!(harness.contains("0 running, 0 waiting, 1 done"));

    let mut harness = start("summary-de", Layout::Classic, "de");
    copy_to_other_side(&mut harness, "Zur anderen Seite kopieren →");
    assert!(harness.contains("0 laufen, 1 wartet, 0 erledigt"));
    harness.drive_transfers_until(finished);
    assert!(harness.contains("0 laufen, 0 warten, 1 erledigt"));
    harness.click("▾ Übertragungen");
    assert!(harness.contains("0 laufen, 0 warten, 1 erledigt"));

    let german = crate::i18n::load("de");
    assert_eq!(german.count("transfer.summary.running", 1), "1 läuft");
    assert_eq!(german.count("transfer.summary.running", 2), "2 laufen");
    assert_eq!(german.count("transfer.summary.done", 3), "3 erledigt");
}

#[test]
fn the_transfer_header_keeps_every_control_reachable() {
    for (language, copy, labels) in [
        (
            "en",
            "Copy to other side →",
            [
                "If a file exists:",
                "Pause all",
                "Resume all",
                "Cancel all",
                "Clear finished",
                "History (1)",
            ],
        ),
        (
            "de",
            "Zur anderen Seite kopieren →",
            [
                "Wenn die Datei existiert:",
                "Alle pausieren",
                "Alle fortsetzen",
                "Alle abbrechen",
                "Erledigte entfernen",
                "Verlauf (1)",
            ],
        ),
    ] {
        for size in [NARROW, MEDIUM, NORMAL] {
            let case = format!("{language}-{}", size.width);
            let mut harness = start(
                &format!("transfer-header-{case}"),
                Layout::Classic,
                language,
            );
            harness.resize(size);
            copy_to_other_side(&mut harness, copy);
            assert_fully_visible(&mut harness, labels[5], &case);
            if size == NORMAL {
                assert!(harness.has(labels[1]), "{case}");
            } else {
                assert!(!harness.has(labels[1]), "{case}: the header is not compact");
                open_transfer_menu(&mut harness);
            }
            for label in labels {
                assert_fully_visible(&mut harness, label, &case);
            }
        }
    }
    let mut harness = start("transfer-header-actions", Layout::Classic, "de");
    harness.resize(NARROW);
    copy_to_other_side(&mut harness, "Zur anderen Seite kopieren →");
    open_transfer_menu(&mut harness);
    harness.click("    Beide behalten");
    assert_eq!(
        harness.app.transfers.policy(),
        hoplix_core::ConflictPolicy::Rename
    );
    assert!(harness.app.menu.is_none());
    open_transfer_menu(&mut harness);
    assert!(harness.has("✓ Beide behalten"));
    harness.click("Alle pausieren");
    assert!(
        harness
            .app
            .transfer_jobs
            .iter()
            .all(|job| job.status == hoplix_core::JobStatus::Paused)
    );
    open_transfer_menu(&mut harness);
    harness.click("Alle abbrechen");
    open_transfer_menu(&mut harness);
    harness.click("Erledigte entfernen");
    assert!(harness.app.transfer_jobs.is_empty());
}

// File list space

#[test]
fn the_file_list_keeps_five_rows_when_the_transfer_panel_is_open() {
    for language in ["en", "de"] {
        for layout in [Layout::Modern, Layout::Classic] {
            for size in [NARROW, LOW, MEDIUM, NORMAL] {
                let case = format!("{language}-{layout:?}-{}x{}", size.width, size.height);
                let mut harness = start(&format!("rows-{case}"), layout, language);
                harness.resize(size);
                harness.send(Message::Transfer(
                    crate::transfers::TransferAction::TogglePanel,
                ));
                assert!(harness.app.transfer_panel_open, "{case}");
                let rows = visible_rows(&mut harness);
                assert!(rows >= 5, "{case}: only {rows} file rows are visible");
            }
        }
    }
}

// Pane actions

#[test]
fn narrow_panes_move_actions_into_a_menu() {
    let mut harness = start("pane-menu", Layout::Classic, "en");
    harness.resize(MEDIUM);
    let new_folder = harness.find_all("New folder");
    assert_eq!(new_folder.len(), 2);
    assert!(
        new_folder
            .iter()
            .all(|bounds| (bounds.y - new_folder[0].y).abs() < 0.5),
        "the action rows differ"
    );
    assert!(!harness.has("Preview (F3)"));
    open_pane_menu(&mut harness);
    assert_eq!(
        harness.app.menu,
        Some(MenuId::PaneActions(harness.app.panes[0].tabs[0].id))
    );
    assert_fully_visible(&mut harness, "Edit", "pane-menu");
    assert_fully_visible(&mut harness, "Copy to…", "pane-menu");
    harness.click("Preview (F3)");
    assert!(harness.app.preview.open);
    assert!(harness.app.menu.is_none());

    copy_to_other_side(&mut harness, "Copy to other side →");
    assert_eq!(harness.app.transfer_jobs.len(), 1);
    harness.resize(NORMAL);
    assert!(harness.has("Edit"));
    assert!(harness.has("Copy to other side →"));
}
