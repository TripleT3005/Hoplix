use hoplix_core::shown_name;
use iced::keyboard::key::Named;

use super::*;
use crate::app::Dialog;
use crate::commands::Action;
use crate::queue_store::{HistoryMessage, PanelTab};
use crate::search::SearchMessage;

// Constants

const SERVER: &str = "demo@files.example.test";
const SPOOFED_FILE: &str = "invoice\u{202E}fdp.exe";
const SPOOFED_SHOWN: &str = "invoicefdp.exe";
const SPOOFED_FOLDER: &str = "photos\u{2067}gpj.scr";
const FOLDER_SHOWN: &str = "photosgpj.scr";
const ESCAPED_NAME: &str = "colour\u{1b}[31m.txt";

// Helpers

fn server(name: &str) -> Harness {
    let mut harness = Harness::start(name, Layout::Classic, |root| {
        let inner = format!("{SPOOFED_FOLDER}/inner.txt");
        write_files(&root.remote(), &[SPOOFED_FILE, &inner]);
        write_files(&root.data(), &["target/"]);
        // Listed only, since not every file system takes control characters in names.
        fs::write(root.remote().join(fakes::LISTED_EXTRA), ESCAPED_NAME)
            .expect("writing the listing failed");
    });
    let server = fakes::Folder::remote(&harness.root.remote(), SERVER.to_string());
    harness.send(Message::Connected(Ok(server)));
    assert!(harness.tab().file_system.label().is_some());
    let target = text_of(&harness.root.data().join("target"));
    let right = harness.app.panes[1].tabs[0].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(right));
    harness.fill_at(input.center(), &target);
    harness.key(Named::Enter);
    harness
}

fn assert_shown_safely(harness: &mut Harness, step: &str) {
    let unsafe_texts: Vec<String> = harness
        .texts()
        .into_iter()
        .filter(|text| shown_name(text) != text.as_str())
        .collect();
    assert!(unsafe_texts.is_empty(), "{step}: {unsafe_texts:?}");
}

fn finished(app: &Hoplix) -> bool {
    !app.transfer_jobs.is_empty() && app.transfer_jobs.iter().all(|job| job.status.is_finished())
}

// Browsing

#[test]
fn server_names_are_shown_without_control_and_bidi_characters() {
    let mut harness = server("spoofed-names");
    assert!(harness.has(SPOOFED_SHOWN));
    assert!(harness.has(&format!("{FOLDER_SHOWN}/")));
    assert!(harness.has(r"colour\u{1b}[31m.txt"));
    assert_shown_safely(&mut harness, "list");

    harness.click_nth(SPOOFED_SHOWN, 0);
    harness.key(Named::F2);
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Rename { name, .. }) if name == SPOOFED_FILE
    ));
    assert!(harness.has(&format!("Rename “{SPOOFED_SHOWN}”")));
    assert!(harness.has(r"Contains invisible characters: invoice\u{202e}fdp.exe"));
    assert_shown_safely(&mut harness, "rename");
    harness.key(Named::Escape);

    harness.key(Named::Delete);
    assert!(harness.has(&format!("Delete “{SPOOFED_SHOWN}”?")));
    assert_shown_safely(&mut harness, "delete");
    harness.key(Named::Escape);

    harness.send(Message::RunAction(Action::Properties));
    assert!(harness.has(&format!("Properties of “{SPOOFED_SHOWN}”")));
    assert_shown_safely(&mut harness, "properties");
    harness.key(Named::Escape);

    harness.send(Message::Search(SearchMessage::Open));
    harness.type_text("inner*");
    harness.key(Named::Enter);
    assert!(harness.has("inner.txt"));
    assert!(harness.has(FOLDER_SHOWN));
    assert_shown_safely(&mut harness, "search");
    harness.send(Message::Search(SearchMessage::Close(harness.tab().id)));

    harness.double_click(&format!("{FOLDER_SHOWN}/"));
    let folder = text_of(&harness.root.remote().join(SPOOFED_FOLDER));
    assert_eq!(harness.tab().path, folder);
    let title = harness.app.title();
    assert!(title.contains(FOLDER_SHOWN), "{title}");
    assert_eq!(shown_name(&title), title);
    assert!(harness.contains(r"Contains invisible characters: "));
    assert!(harness.contains(r"photos\u{2067}gpj.scr"));
    assert_shown_safely(&mut harness, "folder");

    let id = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(id));
    let missing = text_of(&harness.root.remote().join("missing\u{202E}txt.exe"));
    harness.fill_at(input.center(), &missing);
    harness.key(Named::Enter);
    assert!(harness.contains("missingtxt.exe"));
    assert_shown_safely(&mut harness, "error");
}

// Transfers

#[test]
fn transfers_show_server_names_safely_and_keep_the_real_name() {
    let mut harness = server("spoofed-transfers");
    harness.click_nth(SPOOFED_SHOWN, 0);
    harness.click("Copy to other side →");
    harness.drive_transfers_until(finished);
    let copied = harness.root.data().join("target").join(SPOOFED_FILE);
    assert!(copied.is_file());
    assert_shown_safely(&mut harness, "queue");
    harness.send(Message::History(HistoryMessage::ShowTab(PanelTab::History)));
    assert!(harness.contains(SPOOFED_SHOWN));
    assert_shown_safely(&mut harness, "history");

    harness.click_nth(SPOOFED_SHOWN, 0);
    harness.click("Copy to other side →");
    harness.drive_transfers_until(|app| app.dialog.is_some());
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Conflict { conflict, .. }) if conflict.target_path == text_of(&copied)
    ));
    assert!(harness.contains(SPOOFED_SHOWN));
    assert_shown_safely(&mut harness, "conflict");
}
