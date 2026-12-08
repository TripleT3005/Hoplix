use hoplix_core::{ConflictPolicy, JobStatus};
use iced::keyboard::key::Named;

use super::*;
use crate::app::Dialog;
use crate::transfer_settings::TransferSetting;
use crate::transfers::DropTarget;

// Helpers

fn classic(name: &str, prepare: impl FnOnce(&TestRoot)) -> Harness {
    let mut harness = Harness::start(name, Layout::Classic, |root| {
        write_files(&root.data(), &["a.txt", "b.txt", "target/"]);
        prepare(root);
    });
    let target = text_of(&harness.root.data().join("target"));
    let right = harness.app.panes[1].tabs[0].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(right));
    harness.fill_at(input.center(), &target);
    harness.key(Named::Enter);
    assert_eq!(harness.app.panes[1].tabs[0].path, target);
    harness
}

fn target(harness: &Harness) -> PathBuf {
    harness.root.data().join("target")
}

fn finished(app: &Hoplix) -> bool {
    !app.transfer_jobs.is_empty() && app.transfer_jobs.iter().all(|job| job.status.is_finished())
}

fn statuses(harness: &Harness) -> Vec<JobStatus> {
    harness
        .app
        .transfer_jobs
        .iter()
        .map(|job| job.status.clone())
        .collect()
}

fn drag(harness: &mut Harness, from: Point, to: Point) {
    harness.move_to(from);
    harness.press();
    harness.move_to(Point::new(from.x + 1.0, from.y));
    harness.move_to(Point::new(from.x + 4.0, from.y));
    assert!(!harness.app.drag.as_ref().is_some_and(|drag| drag.moved));
    harness.move_to(Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
    harness.move_to(to);
    assert!(harness.app.drag.as_ref().is_some_and(|drag| drag.moved));
    assert!(harness.has("Release over a tab or pane to copy the selection there."));
    harness.release();
}

// Dragging

#[test]
fn dragging_onto_the_other_pane_copies_the_selection() {
    let mut harness = classic("drag-pane", |_| {});
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.click_with("b.txt", Modifiers::CTRL);
    let pane = harness.bounds("This folder is empty.");
    drag(&mut harness, left.center(), pane.center());
    assert!(harness.app.drag.is_none());
    assert_eq!(harness.app.transfers.snapshots().len(), 2);
    assert!(harness.app.transfer_panel_open);
    assert!(harness.has("▾ Transfers"));

    harness.drive_transfers_until(finished);
    assert_eq!(
        statuses(&harness),
        [JobStatus::Completed, JobStatus::Completed]
    );
    assert!(target(&harness).join("a.txt").is_file());
    assert!(target(&harness).join("b.txt").is_file());
    let names: Vec<&str> = harness.app.panes[1].tabs[0]
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["a.txt", "b.txt"]);
}

#[test]
fn short_movements_do_not_start_a_drag() {
    let mut harness = classic("drag-short", |_| {});
    let left = harness.find_all("a.txt")[0];
    harness.move_to(left.center());
    harness.press();
    harness.move_to(Point::new(left.center().x + 3.0, left.center().y));
    harness.move_to(Point::new(left.center().x + 5.0, left.center().y + 2.0));
    harness.release();
    assert!(harness.app.drag.is_none());
    assert!(harness.app.transfers.snapshots().is_empty());
    assert_eq!(harness.selected(), ["a.txt"]);
}

#[test]
fn dropping_on_the_source_pane_does_nothing() {
    let mut harness = classic("drag-self", |_| {});
    let left = harness.find_all("a.txt")[0];
    let other = harness.find_all("b.txt")[0];
    harness.click_at(left.center());
    drag(
        &mut harness,
        left.center(),
        Point::new(other.center().x, other.center().y + 40.0),
    );
    assert_eq!(harness.app.drop_target, Some(DropTarget::Pane(0)));
    assert!(harness.app.transfers.snapshots().is_empty());
}

#[test]
fn dragging_from_the_right_pane_onto_the_left_pane_copies() {
    let mut harness = classic("drag-right-left", |root| {
        write_files(&root.data(), &["target/t.txt"]);
    });
    let source = harness.bounds("t.txt");
    let drop = harness.find_all("b.txt")[0];
    harness.click_at(source.center());
    assert_eq!(harness.app.focused_pane, 1);
    drag(&mut harness, source.center(), drop.center());
    assert_eq!(harness.app.drop_target, Some(DropTarget::Pane(0)));
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
    harness.drive_transfers_until(finished);
    assert!(harness.root.data().join("t.txt").is_file());
}

#[test]
fn dragging_onto_a_tab_copies_into_that_tab() {
    let mut harness = Harness::start("drag-tab", Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt", "target/"]);
    });
    harness.shortcut("t", Modifiers::CTRL);
    let second = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(second));
    let target = text_of(&harness.root.data().join("target"));
    harness.fill_at(input.center(), &target);
    harness.key(Named::Enter);
    harness.click_nth("data", 0);
    assert_ne!(harness.tab().id, second);

    let file = harness.bounds("a.txt");
    let tab = harness.bounds("target");
    harness.click_at(file.center());
    drag(&mut harness, file.center(), tab.center());
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
    harness.drive_transfers_until(finished);
    assert!(harness.root.data().join("target").join("a.txt").is_file());
}

#[test]
fn the_copy_button_sends_the_selection_to_the_other_pane() {
    let mut harness = classic("copy-button", |_| {});
    harness.click("Copy to other side →");
    assert!(harness.app.transfers.snapshots().is_empty());
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.click("Copy to other side →");
    harness.drive_transfers_until(finished);
    assert!(target(&harness).join("a.txt").is_file());
}

#[test]
fn folder_downloads_skip_listed_names_that_leave_the_target() {
    let mut harness = Harness::start("unsafe-names", Layout::Classic, |root| {
        write_files(&root.remote(), &["pkg/readme.txt"]);
        write_files(&root.data(), &["target/"]);
        let mut extra = vec!["../", "./", "/", "../dotdot.txt", "a/b.txt"];
        if cfg!(windows) {
            extra.extend(["..\\escape.txt", "what?.txt", "a:b", "NUL"]);
        }
        fs::write(
            root.remote().join("pkg").join(fakes::LISTED_EXTRA),
            extra.join("\n"),
        )
        .expect("writing failed");
    });
    let server = fakes::Folder::remote(&harness.root.remote(), "demo@files.example.test".into());
    harness.send(Message::Connected(Ok(server)));
    assert!(harness.tab().file_system.label().is_some());
    let target = text_of(&harness.root.data().join("target"));
    let right = harness.app.panes[1].tabs[0].id;
    let input = harness.input_bounds(&crate::ui::path_input_id(right));
    harness.fill_at(input.center(), &target);
    harness.key(Named::Enter);
    let before = fs::read_dir(harness.root.data())
        .expect("listing failed")
        .count();

    harness.click("pkg/");
    harness.click("Copy to other side →");
    harness.drive_transfers_until(finished);

    let job = &harness.app.transfer_jobs[0];
    assert!(
        matches!(&job.status, JobStatus::Failed(error) if error.kind() == hoplix_core::ErrorKind::InvalidName),
        "{:?}",
        job.status
    );
    let expected = if cfg!(windows) { 9 } else { 5 };
    assert_eq!(job.rejected.len(), expected, "{:?}", job.rejected);
    assert!(harness.contains("Skipped, the name is not allowed here:"));
    let copied = harness.root.data().join("target").join("pkg");
    assert!(copied.join("readme.txt").is_file());
    assert_eq!(
        fs::read_dir(&copied).expect("listing failed").count(),
        1,
        "only the safe file was written"
    );
    assert_eq!(
        fs::read_dir(harness.root.data())
            .expect("listing failed")
            .count(),
        before
    );
    assert!(!harness.root.data().join("dotdot.txt").exists());
    assert!(!harness.root.data().join("escape.txt").exists());

    harness.double_click("pkg/");
    assert!(harness.tab().file_system.label().is_some());
    let shown: Vec<&str> = harness
        .tab()
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert!(shown.contains(&"readme.txt"));
    assert!(
        shown.iter().all(|name| hoplix_core::is_safe_name(name)),
        "{shown:?}"
    );
    assert_eq!(shown.len(), if cfg!(windows) { 5 } else { 1 });
}

#[test]
fn a_second_connection_to_the_same_server_folder_is_no_copy_target() {
    let mut harness = Harness::start("same-server", Layout::Classic, |root| {
        write_files(&root.remote(), &["a.txt"]);
    });
    let mut tabs = Vec::new();
    for pane in 0..2 {
        harness.app.focused_pane = pane;
        let server =
            fakes::Folder::remote(&harness.root.remote(), "demo@files.example.test".into());
        harness.send(Message::Connected(Ok(server)));
        assert!(harness.tab().file_system.label().is_some());
        tabs.push(harness.tab().id);
    }
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.send(Message::Tab(
        tabs[0],
        crate::app::TabMessage::CopyToOtherPane,
    ));
    assert!(harness.app.transfers.snapshots().is_empty());
    assert!(harness.has("Source and target are the same folder."));
    assert!(
        harness
            .app
            .transfer_destinations(tabs[0])
            .iter()
            .all(|(tab, _)| *tab != tabs[1])
    );
    assert_eq!(
        fs::read(harness.root.remote().join("a.txt")).expect("reading failed"),
        b"a.txt"
    );
}

#[test]
fn the_copy_to_list_sends_the_selection_to_another_tab() {
    let mut harness = Harness::start("copy-to", Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt", "target/"]);
    });
    harness.shortcut("t", Modifiers::CTRL);
    let second = harness.tab().id;
    let input = harness.input_bounds(&crate::ui::path_input_id(second));
    let target = text_of(&harness.root.data().join("target"));
    harness.fill_at(input.center(), &target);
    harness.key(Named::Enter);
    harness.click_nth("data", 0);

    let placeholder = harness.bounds("Copy to…");
    harness.click_at(placeholder.center());
    assert!(harness.app.transfers.snapshots().is_empty());
    harness.click("a.txt");
    harness.pick_at(placeholder.center(), 0, 1, 13.0);
    assert_eq!(harness.app.transfers.snapshots().len(), 1);
    harness.drive_transfers_until(finished);
    assert!(harness.root.data().join("target").join("a.txt").is_file());
}

// Panel

#[test]
fn panel_buttons_pause_resume_cancel_and_retry() {
    let mut harness = classic("panel", |_| {});
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.click("Copy to other side →");
    assert_eq!(statuses(&harness), [JobStatus::Queued]);
    assert!(harness.has("Waiting"));

    harness.click("Pause");
    assert_eq!(statuses(&harness), [JobStatus::Paused]);
    harness.click("Resume");
    assert_eq!(statuses(&harness), [JobStatus::Queued]);
    harness.click("Cancel");
    assert_eq!(statuses(&harness), [JobStatus::Cancelled]);
    assert!(harness.has("Cancelled"));
    harness.click("Retry");
    assert_eq!(statuses(&harness), [JobStatus::Queued]);

    harness.drive_transfers_until(finished);
    assert_eq!(statuses(&harness), [JobStatus::Completed]);
    harness.click("Remove");
    assert!(harness.app.transfer_jobs.is_empty());
    assert!(harness.has("History (2)"));
}

#[test]
fn the_panel_collapses_and_changes_the_policy() {
    let mut harness = classic("panel-policy", |_| {});
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.click("Copy to other side →");
    harness.click("Pause all");
    assert_eq!(statuses(&harness), [JobStatus::Paused]);
    harness.click("Resume all");
    assert_eq!(statuses(&harness), [JobStatus::Queued]);

    let label = harness.bounds("If a file exists:");
    harness.pick_at(
        Point::new(label.x + label.width + 40.0, label.center_y()),
        3,
        5,
        13.0,
    );
    assert_eq!(harness.app.transfers.policy(), ConflictPolicy::Rename);

    harness.click("Cancel all");
    assert_eq!(statuses(&harness), [JobStatus::Cancelled]);
    harness.click("Clear finished");
    assert!(harness.app.transfer_jobs.is_empty());

    harness.click("Copy to other side →");
    harness.click("▾ Transfers");
    assert!(!harness.app.transfer_panel_open);
    assert!(harness.has("▸ Transfers"));
    assert!(!harness.has("Pause"));
}

#[test]
fn failed_transfers_can_be_retried() {
    let mut harness = classic("retry", |_| {});
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.click("Copy to other side →");
    let data = harness.root.data();
    fs::rename(data.join("a.txt"), data.join("moved.txt")).expect("moving failed");
    harness.drive_transfers_until(finished);
    assert!(matches!(statuses(&harness)[0], JobStatus::Failed(_)));
    assert!(harness.contains("1 failed"));
    assert!(harness.contains("The path does not exist"));

    fs::rename(data.join("moved.txt"), data.join("a.txt")).expect("moving back failed");
    harness.click("Retry");
    harness.drive_transfers_until(|app| {
        app.transfer_jobs
            .iter()
            .all(|job| job.status == JobStatus::Completed)
    });
    assert!(target(&harness).join("a.txt").is_file());
}

// Conflicts

#[test]
fn conflicts_ask_and_can_apply_to_all() {
    let mut harness = classic("conflicts", |root| {
        write_files(&root.data(), &["c.txt"]);
        fs::write(root.data().join("target").join("a.txt"), "x").expect("writing failed");
        fs::write(root.data().join("target").join("b.txt"), "y").expect("writing failed");
        fs::write(root.data().join("target").join("c.txt"), "z").expect("writing failed");
    });
    harness.send(Message::TransferSetting(TransferSetting::Parallel(1)));
    let left = harness.find_all("a.txt")[0];
    harness.click_at(left.center());
    harness.shortcut("a", Modifiers::CTRL);
    harness.click_with(
        &format!("target{}", std::path::MAIN_SEPARATOR),
        Modifiers::CTRL,
    );
    assert_eq!(harness.selected(), ["a.txt", "b.txt", "c.txt"]);
    harness.click("Copy to other side →");

    harness.drive_transfers_until(|app| app.dialog.is_some());
    assert!(harness.has("File already exists"));
    assert!(harness.contains("New file: 5 B"));
    assert!(harness.has("Resume"));
    harness.click("Keep both");
    harness.drive_transfers_until(|app| app.dialog.is_some());
    let Some(Dialog::Conflict { conflict, .. }) = &harness.app.dialog else {
        panic!("no second conflict");
    };
    assert!(conflict.target_path.ends_with("b.txt"));
    harness.click("Do this for all further conflicts");
    assert!(matches!(
        harness.app.dialog,
        Some(Dialog::Conflict {
            apply_to_all: true,
            ..
        })
    ));
    harness.click("Overwrite");
    harness.drive_transfers_until(finished);
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.transfers.policy(), ConflictPolicy::Overwrite);
    let read = |name: &str| fs::read_to_string(target(&harness).join(name)).expect("missing");
    assert_eq!(read("a.txt"), "x");
    assert_eq!(read("a (1).txt"), "a.txt");
    assert_eq!(read("b.txt"), "b.txt");
    assert_eq!(read("c.txt"), "c.txt");
}

#[test]
fn folder_copies_ask_before_replacing_a_name_in_another_spelling() {
    let mut harness = classic("conflict-case", |root| {
        write_files(&root.data(), &["photos/notes.txt", "photos/same.txt"]);
        let existing = root.data().join("target").join("photos");
        fs::create_dir_all(&existing).expect("creating failed");
        fs::write(existing.join("Notes.txt"), "old").expect("writing failed");
        fs::write(existing.join("same.txt"), "old").expect("writing failed");
    });
    let copied = target(&harness).join("photos");
    let ignores_case = copied.join("NOTES.TXT").exists();
    harness.app.transfers.set_policy(ConflictPolicy::Overwrite);
    let folder = harness.find_all(&format!("photos{}", std::path::MAIN_SEPARATOR))[0];
    harness.click_at(folder.center());
    harness.click("Copy to other side →");

    harness.drive_transfers_until(|app| app.dialog.is_some() || finished(app));
    assert_eq!(harness.app.dialog.is_some(), ignores_case);
    if ignores_case {
        assert!(harness.has("File already exists"));
        assert!(harness.contains(
            "The existing file is named “Notes.txt”: the names differ only in upper and lower case."
        ));
        harness.click("Skip");
        harness.drive_transfers_until(finished);
    }
    assert!(harness.app.dialog.is_none());
    assert_eq!(statuses(&harness), [JobStatus::Completed]);
    let read = |name: &str| fs::read_to_string(copied.join(name)).expect("missing");
    assert_eq!(read("same.txt"), "photos/same.txt");
    assert_eq!(read("Notes.txt"), "old");
    if !ignores_case {
        assert_eq!(read("notes.txt"), "photos/notes.txt");
    }
    assert_eq!(harness.app.transfers.policy(), ConflictPolicy::Overwrite);
}

#[test]
fn enter_skips_a_name_in_another_spelling_and_overwrites_the_same_name() {
    let mut harness = classic("conflict-case-enter", |root| {
        write_files(&root.data(), &["photos/notes.txt", "photos/same.txt"]);
        let existing = root.data().join("target").join("photos");
        fs::create_dir_all(&existing).expect("creating failed");
        fs::write(existing.join("Notes.txt"), "old").expect("writing failed");
        fs::write(existing.join("same.txt"), "old").expect("writing failed");
    });
    let copied = target(&harness).join("photos");
    let ignores_case = copied.join("NOTES.TXT").exists();
    harness.send(Message::TransferSetting(TransferSetting::Parallel(1)));
    let folder = harness.find_all(&format!("photos{}", std::path::MAIN_SEPARATOR))[0];
    harness.click_at(folder.center());
    harness.click("Copy to other side →");

    if ignores_case {
        harness.drive_transfers_until(|app| app.dialog.is_some());
        assert!(harness.contains("The existing file is named “Notes.txt”"));
        harness.key(Named::Enter);
    }
    harness.drive_transfers_until(|app| app.dialog.is_some());
    assert!(!harness.contains("upper and lower case"));
    harness.key(Named::Enter);
    harness.drive_transfers_until(finished);
    assert!(harness.app.dialog.is_none());
    let read = |name: &str| fs::read_to_string(copied.join(name)).expect("missing");
    assert_eq!(read("Notes.txt"), "old");
    assert_eq!(read("same.txt"), "photos/same.txt");
}

#[test]
fn one_answer_covers_a_folder_in_another_spelling() {
    let names = ["a.txt", "b.txt", "c.txt"];
    let mut harness = classic("conflict-case-all", |root| {
        write_files(
            &root.data(),
            &["Photos/a.txt", "Photos/b.txt", "Photos/c.txt"],
        );
        let existing = root.data().join("target").join("photos");
        fs::create_dir_all(&existing).expect("creating failed");
        for name in names {
            fs::write(existing.join(name), "old").expect("writing failed");
        }
    });
    let ignores_case = target(&harness).join("PHOTOS").exists();
    harness.send(Message::TransferSetting(TransferSetting::Parallel(1)));
    let folder = harness.find_all(&format!("Photos{}", std::path::MAIN_SEPARATOR))[0];
    harness.click_at(folder.center());
    harness.click("Copy to other side →");

    harness.drive_transfers_until(|app| app.dialog.is_some() || finished(app));
    assert_eq!(harness.app.dialog.is_some(), ignores_case);
    if ignores_case {
        assert!(!harness.has("Resume"));
        assert!(!harness.has("Do this for all further conflicts"));
        harness.click("Do this for all further upper and lower case conflicts in this transfer");
        harness.click("Overwrite");
        harness.drive_transfers_until(|app| app.dialog.is_some() || finished(app));
        assert!(harness.app.dialog.is_none(), "asked again");
        for name in names {
            let content =
                fs::read_to_string(target(&harness).join("photos").join(name)).expect("missing");
            assert_eq!(content, format!("Photos/{name}"));
        }
    }
    assert_eq!(statuses(&harness), [JobStatus::Completed]);
    assert_eq!(harness.app.transfers.policy(), ConflictPolicy::Ask);
}

#[test]
fn conflicts_can_skip_resume_or_cancel() {
    let mut harness = classic("conflict-choices", |root| {
        write_files(&root.data(), &["c.txt"]);
        fs::write(root.data().join("target").join("a.txt"), "a.t").expect("writing failed");
        fs::write(root.data().join("target").join("b.txt"), "old").expect("writing failed");
        fs::write(root.data().join("target").join("c.txt"), "old").expect("writing failed");
    });
    harness.send(Message::TransferSetting(TransferSetting::Parallel(1)));
    for name in ["a.txt", "b.txt", "c.txt"] {
        let file = harness.find_all(name)[0];
        harness.click_at(file.center());
        harness.click("Copy to other side →");
    }

    harness.drive_transfers_until(|app| app.dialog.is_some());
    harness.click("Resume");
    harness.drive_transfers_until(|app| app.dialog.is_some());
    harness.click("Skip");
    harness.drive_transfers_until(|app| app.dialog.is_some());
    harness.click("Cancel transfer");
    harness.drive_transfers_until(finished);
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        statuses(&harness),
        [
            JobStatus::Completed,
            JobStatus::Completed,
            JobStatus::Cancelled
        ]
    );
    let read = |name: &str| fs::read_to_string(target(&harness).join(name)).expect("missing");
    assert_eq!(read("a.txt"), "a.txt");
    assert_eq!(read("b.txt"), "old");
    assert_eq!(read("c.txt"), "old");
    assert_eq!(harness.app.transfers.policy(), ConflictPolicy::Ask);
}
