use super::*;
use crate::session::SavedTab;
use hoplix_core::EntryKind;

fn app_with_layout(layout: Layout) -> Hoplix {
    let settings = Settings {
        layout,
        ..Settings::default()
    };
    let mut app = Hoplix::with_settings(settings, None);
    app.system_mode = Mode::Light;
    for _ in 0..layout.pane_count() {
        app.panes.push(Pane::default());
        let _ = app.open_local_tab(app.panes.len() - 1, None);
    }
    app
}

fn entry(name: &str, kind: EntryKind) -> Entry {
    Entry {
        name: name.to_string(),
        kind,
        size: Some(1),
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

fn file(name: &str) -> Entry {
    entry(name, EntryKind::File)
}

fn temporary_directory(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("hoplix-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating the test directory failed");
    directory
}

// Tabs

#[test]
fn tabs_open_and_close() {
    let mut app = app_with_layout(Layout::Modern);
    let _ = app.update(Message::NewTab(0));
    assert_eq!(app.panes[0].tabs.len(), 2);
    assert_eq!(app.panes[0].active, 1);
    let _ = app.update(Message::CloseTab(2));
    assert_eq!(app.panes[0].tabs.len(), 1);
    assert_eq!(app.panes[0].active, 0);
    let _ = app.update(Message::CloseTab(1));
    assert!(app.panes[0].tabs.is_empty());
    assert!(app.focused_tab().is_none());
}

#[test]
fn layout_switch_merges_and_splits_panes() {
    let mut app = app_with_layout(Layout::Classic);
    app.focused_pane = 1;
    app.settings.layout = Layout::Modern;
    let _ = app.apply_layout();
    assert_eq!(app.panes.len(), 1);
    assert_eq!(app.panes[0].tabs.len(), 2);
    assert_eq!(app.focused_pane, 0);
    app.settings.layout = Layout::Classic;
    let _ = app.apply_layout();
    assert_eq!(app.panes.len(), 2);
    assert_eq!(app.panes[1].tabs.len(), 1);
}

// Listing

#[test]
fn stale_listings_are_ignored_and_failures_keep_entries() {
    let mut app = app_with_layout(Layout::Modern);
    let _ = app.navigate(1, "/first".to_string());
    let _ = app.navigate(1, "/second".to_string());
    app.finish_listing(1, 1, "/first".to_string(), Ok(vec![file("old")]));
    assert_eq!(app.panes[0].tabs[0].state, LoadState::Loading);

    app.finish_listing(1, 2, "/second".to_string(), Ok(vec![file("b"), file("a")]));
    let tab = &app.panes[0].tabs[0];
    assert_eq!(tab.path, "/second");
    assert_eq!(tab.entries[0].name, "a");

    let _ = app.navigate(1, "/missing".to_string());
    let error = Error::new(ErrorKind::NotFound, "/missing");
    app.finish_listing(1, 3, "/missing".to_string(), Err(error.clone()));
    let tab = &app.panes[0].tabs[0];
    assert_eq!(tab.state, LoadState::Failed(error));
    assert_eq!(tab.path, "/second");
    assert_eq!(tab.path_input, "/second");
    assert_eq!(tab.entries.len(), 2);
}

#[test]
fn finished_transfers_into_a_listing_tab_wait_for_one_more_listing() {
    use crate::transfers::{Direction, TransferTarget};
    use hoplix_core::JobStatus;

    let mut app = app_with_layout(Layout::Modern);
    let _ = app.navigate(1, "/target".to_string());
    app.finish_listing(1, 1, "/target".to_string(), Ok(vec![file("a")]));
    let file_system = Arc::clone(&app.panes[0].tabs[0].file_system);
    let finish = |app: &mut Hoplix, id: JobId| {
        app.transfer_targets.insert(
            id,
            TransferTarget {
                file_system: Arc::clone(&file_system),
                directory: "/target".to_string(),
                direction: Direction::Copy,
                site_limits: Vec::new(),
            },
        );
        let _ = app.update(Message::TransferEvent(TransferEvent::Updated(
            JobSnapshot {
                id,
                name: format!("file{id}"),
                source_path: format!("/source/file{id}"),
                target_path: format!("/target/file{id}"),
                is_directory: false,
                status: JobStatus::Completed,
                transferred: 1,
                existing_bytes: 0,
                total: Some(1),
                files_done: 1,
                files_total: Some(1),
                skipped: 0,
                rejected: Vec::new(),
                bytes_per_second: 0.0,
                current_file: None,
                checksum: None,
                elapsed: Duration::ZERO,
            },
        )));
    };

    finish(&mut app, 1);
    assert_eq!(app.panes[0].tabs[0].request, 2);
    assert_eq!(app.panes[0].tabs[0].state, LoadState::Loading);
    finish(&mut app, 2);
    finish(&mut app, 3);
    assert_eq!(app.panes[0].tabs[0].request, 2);
    assert!(app.panes[0].tabs[0].relist_pending);

    let listed = |app: &mut Hoplix, request: u64| {
        let entries = vec![file("a"), file("file1")];
        let _ = app.update(Message::Listed(
            1,
            request,
            "/target".to_string(),
            Ok(entries),
        ));
    };
    listed(&mut app, 2);
    assert_eq!(app.panes[0].tabs[0].request, 3);
    assert!(!app.panes[0].tabs[0].relist_pending);
    listed(&mut app, 3);
    let tab = &app.panes[0].tabs[0];
    assert_eq!(tab.request, 3);
    assert_eq!(tab.state, LoadState::Ready);
}

#[test]
fn refreshing_keeps_the_selection_and_cursor_on_the_same_entries() {
    let mut app = app_with_layout(Layout::Modern);
    let _ = app.navigate(1, "/folder".to_string());
    let request = app.panes[0].tabs[0].request;
    app.finish_listing(
        1,
        request,
        "/folder".to_string(),
        Ok(vec![file("b"), file("c")]),
    );
    let tab = &mut app.panes[0].tabs[0];
    tab.selection = vec![1];
    tab.cursor = Some(1);

    let _ = app.navigate(1, "/folder".to_string());
    let request = app.panes[0].tabs[0].request;
    let entries = vec![file("a"), file("b"), file("c")];
    app.finish_listing(1, request, "/folder".to_string(), Ok(entries));
    let tab = &app.panes[0].tabs[0];
    assert_eq!(tab.selection, [2]);
    assert_eq!(tab.cursor, Some(2));

    let _ = app.navigate(1, "/folder".to_string());
    let request = app.panes[0].tabs[0].request;
    app.finish_listing(1, request, "/folder".to_string(), Ok(vec![file("a")]));
    let tab = &app.panes[0].tabs[0];
    assert!(tab.selection.is_empty());
    assert_eq!(tab.cursor, Some(0));
}

#[test]
fn sorting_toggles_the_order() {
    let mut app = app_with_layout(Layout::Modern);
    app.panes[0].tabs[0].entries = vec![file("a"), file("b")];
    let _ = app.update(Message::Tab(1, TabMessage::SortBy(SortKey::Name)));
    assert_eq!(app.panes[0].tabs[0].sort_order, SortOrder::Descending);
    assert_eq!(app.panes[0].tabs[0].entries[0].name, "b");
    let _ = app.update(Message::Tab(1, TabMessage::SortBy(SortKey::Size)));
    assert_eq!(app.panes[0].tabs[0].sort_order, SortOrder::Ascending);
}

// Dialogs

#[test]
fn dialogs_open_for_the_selection_and_validate_names() {
    let mut app = app_with_layout(Layout::Modern);
    app.panes[0].tabs[0].entries = vec![entry("docs", EntryKind::Directory), file("a.txt")];
    let _ = app.update(Message::Tab(1, TabMessage::Select(0)));
    let _ = app.update(Message::Tab(1, TabMessage::Delete));
    assert_eq!(app.dialog, None, "the tab has not listed a folder yet");

    let tab = &mut app.panes[0].tabs[0];
    tab.path = "/data".to_string();
    tab.state = LoadState::Ready;
    tab.clear_selection();
    let _ = app.update(Message::Tab(1, TabMessage::Rename));
    assert_eq!(app.dialog, None);

    let _ = app.update(Message::Tab(1, TabMessage::Select(0)));
    let _ = app.update(Message::Tab(1, TabMessage::Delete));
    assert_eq!(
        app.dialog,
        Some(Dialog::Delete {
            tab: 1,
            directory: "/data".to_string(),
            names: vec!["docs".to_string()],
            is_directory: true
        })
    );
    let _ = app.update(Message::DialogCancelled);
    assert_eq!(app.dialog, None);

    let _ = app.update(Message::Tab(1, TabMessage::Rename));
    assert!(!app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    let _ = app.update(Message::DialogInput("a/b".to_string()));
    assert!(!app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    let _ = app.update(Message::DialogInput("documents".to_string()));
    assert!(app.dialog.as_ref().is_some_and(Dialog::can_confirm));
}

#[test]
fn host_key_answers_close_the_prompt() {
    let mut app = app_with_layout(Layout::Modern);
    let error = Error::new(ErrorKind::UnknownHostKey, "SHA256:abc").at_address("host.test", 22);
    let _ = app.update(Message::Connected(Err(error)));
    assert_eq!(
        app.dialog,
        Some(Dialog::HostKey {
            fingerprint: "SHA256:abc".to_string(),
            certificate: false,
            host: String::new(),
            jump: false,
            relay: false,
            address: HostAddress::new("host.test", 22),
            upload: None,
        })
    );
    let _ = app.update(Message::DialogCancelled);
    assert_eq!(app.dialog, None);

    let error =
        Error::new(ErrorKind::UntrustedCertificate, "SHA256:AB:CD").at_address("host.test", 990);
    let _ = app.update(Message::Connected(Err(error)));
    assert_eq!(
        app.dialog,
        Some(Dialog::HostKey {
            fingerprint: "SHA256:AB:CD".to_string(),
            certificate: true,
            host: String::new(),
            jump: false,
            relay: false,
            address: HostAddress::new("host.test", 990),
            upload: None,
        })
    );
    let _ = app.update(Message::DialogCancelled);
    assert!(!app.connect_form.connecting);

    let failure = Error::new(ErrorKind::AuthenticationFailed, "demo@host");
    let _ = app.update(Message::Connected(Err(failure.clone())));
    assert_eq!(app.connect_form.error, Some(failure));
}

#[test]
fn invalid_connect_forms_do_not_connect() {
    let mut app = app_with_layout(Layout::Modern);
    let _ = app.update(Message::ConnectSubmitted);
    assert!(!app.connect_form.connecting);
    assert!(app.connect_form.invalid.is_some());
}

// Session

#[test]
fn sessions_restore_local_and_offline_tabs_and_reconnect_in_place() {
    let settings = Settings {
        layout: Layout::Classic,
        ..Settings::default()
    };
    let mut app = Hoplix::with_settings(settings, None);
    let site = hoplix_core::Site::new("Web");
    let site_id = site.id.clone();
    app.sites.upsert(site);
    let session = Session {
        window: None,
        focused_pane: 1,
        preview: None,
        tabs: vec![
            SavedTab {
                pane: 0,
                origin: TabOrigin::Local,
                path: "/data".to_string(),
                active: false,
            },
            SavedTab {
                pane: 0,
                origin: TabOrigin::Site(site_id.clone()),
                path: "/var/www".to_string(),
                active: true,
            },
            SavedTab {
                pane: 7,
                origin: TabOrigin::Site("gone".to_string()),
                path: "/x".to_string(),
                active: true,
            },
        ],
    };
    let _ = app.restore_session(&session);
    assert_eq!(app.panes.len(), 2);
    assert_eq!(app.panes[0].tabs.len(), 2);
    assert_eq!(app.panes[0].active, 1);
    assert_eq!(app.panes[0].tabs[1].state, LoadState::Disconnected);
    assert_eq!(app.panes[1].tabs.len(), 1);
    assert_eq!(app.focused_pane, 1);

    let saved = app.session();
    assert_eq!(saved.tabs.len(), 3);
    assert_eq!(saved.tabs[1].origin, TabOrigin::Site(site_id.clone()));
    assert_eq!(saved.tabs[1].path, "/var/www");
    assert!(saved.tabs[1].active);

    let offline = app.panes[0].tabs[1].id;
    let _ = app.update(Message::Reconnect(offline));
    assert_eq!(app.page, Page::Connect);
    assert_eq!(app.focused_pane, 0);
    let _ = app.open_connection(Arc::new(LocalFileSystem));
    assert_eq!(app.page, Page::Browser);
    assert_eq!(app.panes[0].tabs.len(), 2);
    let tab = &app.panes[0].tabs[1];
    assert_eq!(tab.state, LoadState::Loading);
    assert_eq!(tab.origin, TabOrigin::Site(site_id));
    assert!(tab.file_system.label().is_none());
}

#[test]
fn direct_connections_are_not_saved() {
    let mut app = app_with_layout(Layout::Modern);
    let _ = app.open_connection(crate::session::Offline::shared("Direct"));
    assert_eq!(app.panes[0].tabs[1].origin, TabOrigin::Direct);
    let text = app.session().to_text();
    assert_eq!(Session::parse(&text).tabs.len(), 1);
}

// Operations

#[tokio::test]
async fn operations_change_the_local_file_system() {
    let directory = temporary_directory("operations");
    let path = directory.to_string_lossy().into_owned();
    let file_system = LocalFileSystem;

    Operation::CreateDirectory(" new ".to_string())
        .run(&file_system, &path)
        .await
        .expect("creating failed");
    assert!(directory.join("new").is_dir());
    Operation::Rename("new".to_string(), "renamed".to_string())
        .run(&file_system, &path)
        .await
        .expect("renaming failed");
    std::fs::write(directory.join("renamed/inner.txt"), b"x").expect("writing failed");
    Operation::Delete(vec!["renamed".to_string()])
        .run(&file_system, &path)
        .await
        .expect("deleting failed");
    assert!(!directory.join("renamed").exists());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Window

#[test]
fn the_session_keeps_the_normal_window_geometry() {
    let mut app = app_with_layout(Layout::Classic);
    let _ = app.update(Message::WindowSettled(
        WindowChange::Resized(Size::new(1000.0, 700.0)),
        true,
    ));
    let _ = app.update(Message::WindowSettled(
        WindowChange::Moved(Point::new(40.0, 30.0)),
        true,
    ));
    let _ = app.update(Message::WindowSettled(
        WindowChange::Resized(Size::new(1920.0, 1080.0)),
        false,
    ));
    let _ = app.update(Message::WindowSettled(
        WindowChange::Moved(Point::new(-8.0, -8.0)),
        false,
    ));
    let _ = app.update(Message::WindowSettled(
        WindowChange::Resized(Size::new(0.0, 0.0)),
        true,
    ));
    let _ = app.update(Message::WindowSettled(
        WindowChange::Moved(Point::new(-32000.0, -32000.0)),
        true,
    ));
    app.window.maximized = true;
    let window = app.session().window.expect("no window state");
    assert_eq!(
        (window.width, window.height, window.x, window.y),
        (1000.0, 700.0, Some(40.0), Some(30.0))
    );
    assert!(window.maximized);
}
