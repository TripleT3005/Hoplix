use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, MenuId};

// Constants

const NARROW: Size = Size::new(640.0, 520.0);
const MEDIUM: Size = Size::new(760.0, 560.0);
const NORMAL: Size = Size::new(1280.0, 860.0);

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
        write_files(&root.data(), &["a.txt", "docs/inner.txt", "target/"]);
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
    harness.click(label);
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
                let overflow = harness.has(crate::ui::OVERFLOW_LABEL);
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
                    assert_fully_visible(&mut harness, crate::ui::OVERFLOW_LABEL, &case);
                    harness.click(crate::ui::OVERFLOW_LABEL);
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
    harness.click(crate::ui::OVERFLOW_LABEL);
    harness.click("Commands");
    assert!(harness.app.menu.is_none());
    assert!(harness.app.palette.is_some());
    harness.key(Named::Escape);
    assert!(harness.app.palette.is_none());

    harness.click(crate::ui::OVERFLOW_LABEL);
    assert!(harness.has("Commands"));
    harness.key(Named::Escape);
    assert!(harness.app.menu.is_none());
    assert!(!harness.has("Commands"));

    harness.click(crate::ui::OVERFLOW_LABEL);
    let entry = harness.bounds("a.txt");
    harness.click_at(entry.center());
    assert!(harness.app.menu.is_none());

    harness.resize(Size::new(480.0, 520.0));
    harness.click(crate::ui::OVERFLOW_LABEL);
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
    assert_eq!(harness.app.strings.get("browser.up.tooltip"), "Up (Alt+↑)");
    harness.double_click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    assert_ne!(harness.tab().path, root);
    harness.click(crate::ui::UP_LABEL);
    assert_eq!(harness.tab().path, root);

    harness.double_click(&format!("docs{}", std::path::MAIN_SEPARATOR));
    harness.tap(Key::Named(Named::ArrowUp), Modifiers::ALT);
    assert_eq!(harness.tab().path, root);

    let german = crate::i18n::load("de");
    assert_eq!(german.get("browser.up.tooltip"), "Nach oben (Alt+↑)");
    assert_eq!(german.get("bookmarks.tooltip"), "Lesezeichen (Strg+B)");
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
                "History (0)",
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
                "Verlauf (0)",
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
            for label in labels {
                assert_fully_visible(&mut harness, label, &case);
            }
        }
    }
    let mut harness = start("transfer-header-actions", Layout::Classic, "de");
    harness.resize(NARROW);
    copy_to_other_side(&mut harness, "Zur anderen Seite kopieren →");
    harness.click("Alle pausieren");
    assert!(
        harness
            .app
            .transfer_jobs
            .iter()
            .all(|job| job.status == hoplix_core::JobStatus::Paused)
    );
    harness.click("Alle abbrechen");
    harness.click("Erledigte entfernen");
    assert!(harness.app.transfer_jobs.is_empty());
}
