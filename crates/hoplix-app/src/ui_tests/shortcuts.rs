use iced::keyboard::key::Named;

use super::*;
use crate::app::{Dialog, Page};
use crate::commands::Action;
use crate::shortcut_editor::SEARCH_INPUT;
use crate::shortcuts::{Bindable, Shortcut, bindable_by_id};

// Helpers

fn with_files(name: &str) -> Harness {
    Harness::start(name, Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt", "b.txt", "docs/"]);
    })
}

fn bindable(id: &str) -> &'static Bindable {
    bindable_by_id(id).expect("unknown action")
}

fn shortcut(text: &str) -> Shortcut {
    Shortcut::parse(text).expect("invalid shortcut")
}

fn bindings(harness: &Harness, id: &str) -> Vec<Shortcut> {
    harness
        .app
        .settings
        .shortcuts
        .bindings(bindable(id))
        .to_vec()
}

fn saved_text(harness: &Harness) -> String {
    fs::read_to_string(harness.root.config().join("settings.conf"))
        .expect("reading the settings failed")
}

fn search(harness: &mut Harness, query: &str) {
    if harness.app.page != Page::Settings {
        harness.send(Message::ShowPage(Page::Settings));
    }
    harness.click("Keyboard shortcuts");
    let input = harness.input_bounds(SEARCH_INPUT);
    harness.fill_at(input.center(), query);
}

fn change(harness: &mut Harness, query: &str) {
    search(harness, query);
    harness.click("Change");
    assert!(harness.app.shortcut_editor.capture.is_some());
    assert!(harness.has("Press the new shortcut…"));
}

fn browse(harness: &mut Harness) {
    harness.send(Message::ShowPage(Page::Browser));
    assert_eq!(harness.app.page, Page::Browser);
}

fn renaming(harness: &Harness) -> bool {
    matches!(harness.app.dialog, Some(Dialog::Rename { .. }))
}

// Rebinding

#[test]
fn a_new_shortcut_triggers_the_action_and_shows_everywhere() {
    let mut harness = with_files("shortcuts-rebind");
    change(&mut harness, "rename");
    harness.shortcut("r", Modifiers::CTRL);
    assert!(harness.app.shortcut_editor.capture.is_none());
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("Ctrl+R")]);
    assert!(harness.has("Ctrl+R"));
    assert!(harness.has("Reset"));
    assert!(saved_text(&harness).contains("shortcut.file.rename = Ctrl+R\n"));

    browse(&mut harness);
    harness.click("a.txt");
    harness.key(Named::F2);
    assert!(!renaming(&harness));
    harness.shortcut("r", Modifiers::CTRL);
    assert!(renaming(&harness));
    harness.key(Named::Escape);

    harness.right_click("a.txt");
    assert!(harness.has("Ctrl+R"));
    assert!(!harness.has("F2"));
    harness.key(Named::Escape);

    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("rename");
    assert!(harness.has("Ctrl+R"));
    harness.key(Named::Escape);
}

#[test]
fn tooltips_and_buttons_follow_the_binding() {
    let mut harness = with_files("shortcuts-labels");
    assert!(harness.has("Preview (F3)"));
    change(&mut harness, "preview");
    harness.key(Named::F6);
    browse(&mut harness);
    assert!(harness.has("Preview (F6)"));
    assert!(!harness.has("Preview (F3)"));
    assert_eq!(
        harness
            .app
            .with_shortcut(harness.app.strings.get("browser.up.tooltip"), &Action::Up),
        "Up (Alt+↑)"
    );

    change(&mut harness, "bookmark this");
    harness.key(Named::Backspace);
    assert!(bindings(&harness, "bookmark.add").is_empty());
    assert_eq!(
        harness.app.with_shortcut(
            harness.app.strings.get("bookmarks.tooltip"),
            &Action::AddBookmark
        ),
        "Bookmarks"
    );
    assert_eq!(
        harness
            .app
            .text_with_shortcut("filter.placeholder", &Action::Filter),
        "Filter names (Ctrl+F), * and ? as wildcards"
    );
}

#[test]
fn a_second_shortcut_can_be_added() {
    let mut harness = with_files("shortcuts-add");
    search(&mut harness, "rename");
    harness.click("Add");
    harness.key(Named::F6);
    assert_eq!(
        bindings(&harness, "file.rename"),
        [shortcut("F2"), shortcut("F6")]
    );
    assert!(harness.has("F2, F6"));
    assert_eq!(harness.find_all("Add").len(), 1);

    browse(&mut harness);
    harness.click("a.txt");
    harness.key(Named::F6);
    assert!(renaming(&harness));
    harness.key(Named::Escape);
    harness.key(Named::F2);
    assert!(renaming(&harness));
}

// Conflicts

#[test]
fn a_taken_shortcut_asks_before_it_is_moved() {
    let mut harness = with_files("shortcuts-conflict");
    change(&mut harness, "rename");
    harness.shortcut("d", Modifiers::CTRL);
    assert!(harness.contains("Ctrl+D is already used for “Compare folders”"));
    harness.click("Keep the old one");
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("F2")]);
    assert_eq!(bindings(&harness, "folder.compare"), [shortcut("Ctrl+D")]);

    harness.click("Change");
    harness.shortcut("d", Modifiers::CTRL);
    assert!(harness.has("Replace"));
    harness.key(Named::Escape);
    assert_eq!(harness.app.page, Page::Settings);
    assert!(!harness.has("Replace"));
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("F2")]);

    harness.click("Change");
    harness.shortcut("d", Modifiers::CTRL);
    harness.click("Replace");
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("Ctrl+D")]);
    assert!(bindings(&harness, "folder.compare").is_empty());
    let saved = saved_text(&harness);
    assert!(saved.contains("shortcut.file.rename = Ctrl+D\n"));
    assert!(saved.contains("shortcut.folder.compare = \n"));

    browse(&mut harness);
    harness.click("a.txt");
    harness.shortcut("d", Modifiers::CTRL);
    assert!(renaming(&harness));
    assert!(harness.app.compare.comparison.is_none());
}

#[test]
fn reserved_keys_are_refused_and_escape_cancels() {
    let mut harness = with_files("shortcuts-reserved");
    change(&mut harness, "rename");
    harness.shortcut("c", Modifiers::CTRL);
    assert!(harness.contains("Ctrl+C is needed for typing"));
    assert!(harness.app.shortcut_editor.capture.is_some());
    harness.shortcut("r", Modifiers::default());
    assert!(harness.contains("R would get in the way of typing"));
    harness.tap(Key::Named(Named::Tab), Modifiers::default());
    assert!(harness.contains("Tab is needed for typing"));
    harness.key(Named::Escape);
    assert!(harness.app.shortcut_editor.capture.is_none());
    assert_eq!(harness.app.page, Page::Settings);
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("F2")]);
    assert!(!saved_text(&harness).contains("shortcut."));

    harness.click("Change");
    harness.key(Named::Delete);
    assert!(bindings(&harness, "file.rename").is_empty());
    assert!(harness.has("none"));
    browse(&mut harness);
    harness.click("a.txt");
    harness.key(Named::F2);
    assert!(!renaming(&harness));
}

// Reset and storage

#[test]
fn shortcuts_survive_a_restart_and_reset() {
    let mut harness = with_files("shortcuts-persist");
    change(&mut harness, "copy path");
    harness.tap(Key::Character("C".into()), Modifiers::CTRL | Modifiers::ALT);
    change(&mut harness, "compare folders");
    harness.key(Named::F7);
    harness.restart();
    assert_eq!(
        bindings(&harness, "file.copy_path"),
        [shortcut("Ctrl+Alt+C")]
    );
    assert_eq!(bindings(&harness, "folder.compare"), [shortcut("F7")]);
    harness.right_click("a.txt");
    assert!(harness.has("Ctrl+Alt+C"));
    harness.key(Named::Escape);

    search(&mut harness, "copy path");
    harness.click("Reset");
    assert_eq!(
        bindings(&harness, "file.copy_path"),
        [shortcut("Ctrl+Shift+C")]
    );
    assert!(
        harness
            .app
            .settings
            .shortcuts
            .is_customised(bindable("folder.compare"))
    );
    harness.click("Reset all");
    assert!(harness.app.settings.shortcuts.is_empty());
    assert!(!saved_text(&harness).contains("shortcut."));
    harness.restart();
    assert!(harness.app.settings.shortcuts.is_empty());
}

#[test]
fn broken_entries_in_the_file_are_ignored() {
    let mut harness = Harness::start("shortcuts-broken", Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt"]);
        let path = root.config().join("settings.conf");
        let mut text = fs::read_to_string(&path).expect("reading the settings failed");
        text.push_str(
            "shortcut.file.rename = Ctrl+Nonsense\nshortcut.file.fly = F9\n\
             shortcut.file.delete = F6\nshortcut.file.edit = Ctrl+K\n",
        );
        fs::write(&path, text).expect("writing the settings failed");
    });
    assert_eq!(bindings(&harness, "file.rename"), [shortcut("F2")]);
    assert_eq!(bindings(&harness, "file.delete"), [shortcut("F6")]);
    assert!(bindings(&harness, "file.edit").is_empty());
    harness.shortcut("k", Modifiers::CTRL);
    assert!(harness.app.palette.is_some());
}

// Defaults and language

#[test]
fn default_shortcuts_keep_working() {
    let mut harness = with_files("shortcuts-defaults");
    assert!(harness.app.settings.shortcuts.is_empty());
    harness.click("a.txt");
    harness.key(Named::F2);
    assert!(renaming(&harness));
    harness.key(Named::Escape);
    harness.tap(Key::Named(Named::Enter), Modifiers::ALT);
    assert!(matches!(harness.app.dialog, Some(Dialog::Properties(_))));
    harness.key(Named::Escape);
    harness.shortcut("t", Modifiers::CTRL);
    assert_eq!(harness.app.panes[0].tabs.len(), 2);
}

#[test]
fn german_shows_localised_modifiers() {
    let mut harness = with_files("shortcuts-german");
    harness.send(Message::LanguageSelected(Some("de".to_string())));
    harness.right_click("a.txt");
    assert!(harness.has("Strg+Umschalt+C"));
    assert!(harness.has("Entf"));
    harness.key(Named::Escape);
    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("vergleichen");
    assert!(harness.has("Strg+D"));
    harness.key(Named::Escape);
    harness.send(Message::ShowPage(Page::Settings));
    harness.click("Tastenkürzel");
    assert!(harness.has("Strg+Umschalt+F"));
    assert!(harness.has("Ändern"));
}

// Screenshots

#[test]
#[ignore = "writes screenshots to HOPLIX_SHOT_DIR"]
fn shortcut_settings_screenshots() {
    use crate::settings::ThemePreference;
    use crate::settings_navigation::{NavigationMessage, Section};
    use crate::shortcut_editor::ShortcutMessage;

    let output = PathBuf::from(std::env::var("HOPLIX_SHOT_DIR").expect("no HOPLIX_SHOT_DIR"));
    for language in ["en", "de"] {
        for theme in [ThemePreference::Light, ThemePreference::Dark] {
            for size in [Size::new(1280.0, 860.0), Size::new(760.0, 560.0)] {
                let mut harness = with_files("shortcuts-shots");
                Settings {
                    language: Some(language.to_string()),
                    theme,
                    ..Settings::default()
                }
                .save(&harness.root.config())
                .expect("saving the settings failed");
                harness.restart();
                harness.resize(size);
                harness
                    .app
                    .settings
                    .shortcuts
                    .assign(bindable("file.copy_path"), vec![shortcut("Ctrl+Alt+C")]);
                harness.send(Message::ShowPage(Page::Settings));
                harness.send(Message::Shortcut(ShortcutMessage::Change("app.settings")));
                harness.shortcut("t", Modifiers::CTRL);
                harness.send(Message::SettingsNavigation(NavigationMessage::Jump(
                    Section::Shortcuts,
                )));
                harness.redraw();
                let (width, height, rgba) = harness.screenshot();
                let theme = if theme == ThemePreference::Dark {
                    "dark"
                } else {
                    "light"
                };
                let name = format!("shortcuts-{language}-{theme}-{width}x{height}.rgba");
                fs::write(output.join(name), rgba).expect("writing the screenshot failed");
            }
        }
    }
}
