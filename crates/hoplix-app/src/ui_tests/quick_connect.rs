use hoplix_core::{SecretBackend, Site, SiteList, Vault, secret_name};
use iced::keyboard::key::Named;

use super::fakes::{fingerprint, password};
use super::*;
use crate::app::{Dialog, MasterMode, MenuId, Page};
use crate::session::TabOrigin;
use crate::ui::{OVERFLOW_LABEL, SITES_MENU_LABEL};

// Constants

const HOST: &str = "files.example.test";
const NORMAL: Size = Size::new(1280.0, 860.0);
const NARROW: Size = Size::new(480.0, 560.0);
const TOP_BAR_HEIGHT: f32 = 48.0;

// Helpers

fn site(name: &str, folder: &str) -> Site {
    Site {
        host: HOST.to_string(),
        username: "demo".to_string(),
        folder: folder.to_string(),
        ..Site::new(name)
    }
}

fn prepare(root: &TestRoot, sites: Vec<Site>, language: &str) {
    Settings {
        language: Some(language.to_string()),
        ..Settings::default()
    }
    .save(&root.config())
    .expect("saving the settings failed");
    fs::write(
        root.config().join("known_hosts"),
        format!("{HOST}:22 {}\n", fingerprint(HOST)),
    )
    .expect("writing failed");
    let mut list = SiteList::default();
    for site in sites {
        list.upsert(site);
    }
    list.save(&root.config()).expect("saving the sites failed");
}

fn start(name: &str, sites: Vec<Site>, language: &str) -> Harness {
    let language = language.to_string();
    let mut harness = Harness::start(name, Layout::Modern, move |root| {
        prepare(root, sites, &language);
    });
    harness.resize(NORMAL);
    harness
}

fn grouped_sites() -> Vec<Site> {
    vec![
        site("Web", ""),
        site("Shop", "Work"),
        site("Backup", "Work/Archive"),
    ]
}

fn open_sites_menu(harness: &mut Harness) {
    harness.click(SITES_MENU_LABEL);
    assert_eq!(harness.app.menu, Some(MenuId::Sites));
}

fn open_top_overflow(harness: &mut Harness) {
    let button = harness
        .find_all(OVERFLOW_LABEL)
        .into_iter()
        .find(|bounds| bounds.y < TOP_BAR_HEIGHT)
        .unwrap_or_else(|| panic!("no top bar menu in {:?}", harness.texts()));
    harness.click_at(button.center());
    assert_eq!(harness.app.menu, Some(MenuId::TopBar));
}

fn fully_visible(harness: &mut Harness, label: &str) -> Rectangle {
    let (bounds, visible) = harness
        .find_texts(label)
        .first()
        .copied()
        .unwrap_or_else(|| panic!("{label:?} not found in {:?}", harness.texts()));
    let visible = visible.unwrap_or_else(|| panic!("{label:?} is hidden"));
    assert!(
        visible.width + 0.5 >= bounds.width && visible.height + 0.5 >= bounds.height,
        "{label:?} is cut off: {visible:?} of {bounds:?}"
    );
    assert!(
        visible.x >= 0.0
            && visible.x + visible.width <= harness.viewport.width + 0.5
            && visible.y + visible.height <= harness.viewport.height + 0.5,
        "{label:?} leaves the window: {visible:?}"
    );
    visible
}

fn site_tabs(harness: &Harness) -> usize {
    harness.app.panes[0]
        .tabs
        .iter()
        .filter(|tab| matches!(tab.origin, TabOrigin::Site(_)))
        .count()
}

// Menu

#[test]
fn the_menu_lists_the_sites_by_group() {
    let mut harness = start("quick-groups", grouped_sites(), "en");
    assert!(harness.has("Sites"));
    assert!(!harness.has("Shop"));
    open_sites_menu(&mut harness);
    let order: Vec<f32> = [
        "Web",
        "Work",
        "Shop",
        "Work/Archive",
        "Backup",
        "Manage sites…",
    ]
    .into_iter()
    .map(|label| fully_visible(&mut harness, label).y)
    .collect();
    assert!(
        order.windows(2).all(|pair| pair[0] < pair[1]),
        "wrong order: {order:?}"
    );
    assert_eq!(harness.find_all(&format!("sftp://{HOST}")).len(), 3);

    harness.key(Named::Escape);
    assert!(harness.app.menu.is_none());
    assert!(!harness.has("Shop"));

    open_sites_menu(&mut harness);
    harness.click(SITES_MENU_LABEL);
    assert!(harness.app.menu.is_none());
}

#[test]
fn the_main_part_and_the_manage_entry_open_the_site_manager() {
    let mut harness = start("quick-manage", grouped_sites(), "en");
    harness.click("Sites");
    assert_eq!(harness.app.page, Page::Sites);
    harness.click("Back");

    open_sites_menu(&mut harness);
    harness.click("Manage sites…");
    assert_eq!(harness.app.page, Page::Sites);
    assert!(harness.app.menu.is_none());
    assert!(harness.has("▾ Work"));
}

#[test]
fn the_empty_menu_says_so_and_offers_the_site_manager() {
    for (language, empty, manage) in [
        ("en", "No saved sites yet", "Manage sites…"),
        (
            "de",
            "Noch keine gespeicherten Server",
            "Server verwalten …",
        ),
    ] {
        let mut harness = start(&format!("quick-empty-{language}"), Vec::new(), language);
        open_sites_menu(&mut harness);
        fully_visible(&mut harness, empty);
        harness.click(empty);
        assert_eq!(harness.app.menu, Some(MenuId::Sites));
        harness.click(manage);
        assert_eq!(harness.app.page, Page::Sites);
    }
}

#[test]
fn long_lists_scroll_inside_the_window() {
    let sites = (1..=40)
        .map(|index| site(&format!("Site {index:02}"), ""))
        .collect();
    let mut harness = start("quick-long", sites, "en");
    harness.resize(Size::new(760.0, 400.0));
    open_sites_menu(&mut harness);
    let first = fully_visible(&mut harness, "Site 01");
    assert!(
        harness
            .find_texts("Manage sites…")
            .first()
            .is_some_and(|(_, visible)| visible.is_none())
    );
    harness.move_to(first.center());
    harness.event(Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -5000.0 },
    }));
    fully_visible(&mut harness, "Site 40");
    harness.click("Manage sites…");
    assert_eq!(harness.app.page, Page::Sites);
}

// Connecting

#[test]
fn a_site_without_a_saved_password_asks_for_it_like_the_site_manager() {
    let mut harness = start("quick-ask", grouped_sites(), "en");
    open_sites_menu(&mut harness);
    harness.click("Shop");
    assert!(harness.app.menu.is_none());
    assert_eq!(harness.app.page, Page::Connect);
    assert_eq!(harness.app.connect_form.host, HOST);
    assert!(harness.app.connect_form.password.is_empty());
    harness.fill("Password", password());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);
    assert_eq!(harness.tab().title.as_deref(), Some("Shop"));
    assert!(harness.has("Shop: remote"));
}

#[test]
fn a_site_with_a_saved_password_connects_directly() {
    let saved = Site {
        save_secrets: true,
        ..site("Web", "")
    };
    let id = saved.id.clone();
    let mut harness = start("quick-saved", vec![saved], "en");
    harness.store_keyring_secret(&id, password());
    let before = site_tabs(&harness);
    open_sites_menu(&mut harness);
    harness.click("Web");
    assert_eq!(harness.app.page, Page::Browser);
    assert_eq!(site_tabs(&harness), before + 1);
    assert!(harness.has("Web: remote"));
}

#[test]
fn a_locked_vault_is_unlocked_before_connecting() {
    let saved = Site {
        save_secrets: true,
        ..site("Web", "")
    };
    let master = test_password();
    let vault_master = master.clone();
    let mut harness = Harness::start("quick-vault", Layout::Modern, move |root| {
        let id = saved.id.clone();
        prepare(root, vec![saved], "en");
        let mut vault = Vault::create_with_iterations(&root.config(), &vault_master, 1_000)
            .expect("creating the vault failed");
        vault
            .set(&secret_name(&id), password())
            .expect("storing failed");
    });
    harness.resize(NORMAL);
    assert_eq!(harness.app.secret_backend, SecretBackend::Vault);
    open_sites_menu(&mut harness);
    harness.click("Web");
    assert!(matches!(
        harness.app.dialog,
        Some(Dialog::MasterPassword {
            mode: MasterMode::Unlock,
            ..
        })
    ));
    harness.type_text(&master);
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.page, Page::Browser);
    assert!(harness.has("Web: remote"));
}

// Narrow window

#[test]
fn narrow_windows_list_the_sites_in_the_overflow_menu() {
    for (language, heading, manager) in [
        ("en", "Connect to", "Sites"),
        ("de", "Verbinden mit", "Server"),
    ] {
        let mut harness = start(
            &format!("quick-narrow-{language}"),
            grouped_sites(),
            language,
        );
        harness.resize(NARROW);
        assert!(!harness.has(SITES_MENU_LABEL));
        open_top_overflow(&mut harness);
        let order: Vec<f32> = [
            manager,
            heading,
            "Web",
            "Work",
            "Shop",
            "Work/Archive",
            "Backup",
        ]
        .into_iter()
        .map(|label| fully_visible(&mut harness, label).y)
        .collect();
        assert!(
            order.windows(2).all(|pair| pair[0] < pair[1]),
            "{language}: wrong order: {order:?}"
        );
        harness.click("Backup");
        assert!(harness.app.menu.is_none());
        assert_eq!(harness.app.page, Page::Connect);
        assert_eq!(harness.app.connect_form.host, HOST);
    }
}

#[test]
fn narrow_windows_without_sites_keep_only_the_site_manager() {
    let mut harness = start("quick-narrow-empty", Vec::new(), "en");
    harness.resize(NARROW);
    open_top_overflow(&mut harness);
    assert!(!harness.has("Connect to"));
    harness.click("Sites");
    assert_eq!(harness.app.page, Page::Sites);
}
