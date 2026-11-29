use hoplix_core::{SITES_FILE, Site, SiteList};
use iced::keyboard::key::Named;

use super::fakes::{fingerprint, password};
use super::*;
use crate::app::{Dialog, Page};
use crate::session::TabOrigin;
use crate::ui::EDITOR_SCROLL_ID;

// Constants

const HOST: &str = "files.example.test";
const SITE_ID: &str = "demo-web";

// Helpers

fn prepare(root: &TestRoot, sites: Vec<Site>, folders: &[&str]) {
    fs::write(
        root.config().join("known_hosts"),
        format!("{HOST}:22 {}\n", fingerprint(HOST)),
    )
    .expect("writing failed");
    write_files(&root.data(), &["projects/site/index.html", "notes.txt"]);
    let mut list = SiteList::default();
    for folder in folders {
        list.add_folder(folder);
    }
    for site in sites {
        list.upsert(site);
    }
    list.save(&root.config()).expect("saving the sites failed");
}

fn site(name: &str, folder: &str) -> Site {
    Site {
        host: HOST.to_string(),
        username: "demo".to_string(),
        folder: folder.to_string(),
        ..Site::new(name)
    }
}

fn editor(name: &str, layout: Layout, sites: Vec<Site>, folders: &'static [&str]) -> Harness {
    let mut harness = Harness::start(name, layout, move |root| prepare(root, sites, folders));
    harness.click("Sites");
    assert_eq!(harness.app.page, Page::Sites);
    harness
}

fn stored(harness: &Harness) -> Vec<Site> {
    SiteList::load(&harness.root.config())
        .expect("reading the sites failed")
        .sites
}

fn form_value(harness: &Harness, read: impl Fn(&crate::site_form::SiteForm) -> String) -> String {
    harness.app.site_form.as_ref().map(read).unwrap_or_default()
}

fn save(harness: &mut Harness) {
    harness.scroll(EDITOR_SCROLL_ID, 4000.0);
    harness.click("Save");
}

fn saved_site(local_path: &str) -> Site {
    Site {
        id: SITE_ID.to_string(),
        save_secrets: true,
        local_path: local_path.to_string(),
        ..site("Web", "")
    }
}

fn connecting(name: &str, layout: Layout) -> (Harness, String) {
    let harness = Harness::start(name, layout, |root| {
        let projects = text_of(&root.data().join("projects"));
        prepare(root, vec![saved_site(&projects)], &[]);
    });
    harness.store_keyring_secret(SITE_ID, password());
    let projects = text_of(&harness.root.data().join("projects"));
    (harness, projects)
}

fn local_tabs_showing(harness: &Harness, pane: usize, path: &str) -> usize {
    harness.app.panes[pane]
        .tabs
        .iter()
        .filter(|tab| tab.is_local() && tab.shows_folder(path))
        .count()
}

// Groups

#[test]
fn typing_a_new_group_creates_it() {
    let mut harness = editor(
        "group-typed",
        Layout::Modern,
        vec![site("Web", ""), site("Mail", "Work")],
        &[],
    );
    harness.click("Web");
    assert!(harness.has("Group"));
    assert!(harness.contains("Groups sort your saved sites"));
    harness.fill("Group", "Customers/Project");
    save(&mut harness);

    let web = stored(&harness)
        .into_iter()
        .find(|candidate| candidate.name == "Web")
        .expect("Web is missing");
    assert_eq!(web.folder, "Customers/Project");
    assert!(harness.has("▾ Customers"));
    assert!(harness.has("▾ Project"));
    assert_eq!(
        harness
            .app
            .site_form
            .as_ref()
            .map(|form| form.groups.options().to_vec()),
        Some(vec![
            "Customers".to_string(),
            "Customers/Project".to_string(),
            "Work".to_string(),
        ])
    );

    harness.restart();
    harness.click("Sites");
    assert!(harness.has("▾ Project"));
    harness.click("Web");
    assert_eq!(
        form_value(&harness, |form| form.folder.clone()),
        "Customers/Project"
    );
}

#[test]
fn an_existing_group_can_be_picked() {
    let mut harness = editor(
        "group-picked",
        Layout::Modern,
        vec![site("Web", "")],
        &["Work", "Home"],
    );
    harness.click("Web");
    harness.fill("Group", "Wo");
    harness.key(Named::Enter);
    assert_eq!(form_value(&harness, |form| form.folder.clone()), "Work");
    save(&mut harness);
    assert_eq!(stored(&harness)[0].folder, "Work");

    harness.fill("Group", "");
    save(&mut harness);
    assert_eq!(stored(&harness)[0].folder, "");
}

#[test]
fn old_site_files_with_folders_still_load() {
    let mut harness = Harness::start("group-legacy", Layout::Modern, |root| {
        fs::write(
            root.config().join(SITES_FILE),
            "# Hoplix sites\nfolder = Old\nfolder = Empty\n\n[site]\nid = 0011223344556677\n\
             name = Legacy\nfolder = Old/Sub\nprotocol = sftp\nhost = files.example.test\n\
             port = 22\nusername = demo\n",
        )
        .expect("writing failed");
    });
    harness.click("Sites");
    assert!(harness.has("▾ Old"));
    assert!(harness.has("▾ Sub"));
    assert!(harness.has("▾ Empty"));
    harness.click("Legacy");
    assert_eq!(form_value(&harness, |form| form.folder.clone()), "Old/Sub");
    harness.fill("Name", "Legacy 2");
    save(&mut harness);
    let list = SiteList::load(&harness.root.config()).expect("readable");
    assert_eq!(list.sites[0].folder, "Old/Sub");
    assert_eq!(list.folders, ["Empty", "Old"]);
}

// Local and remote folders

#[test]
fn the_folder_chooser_picks_a_local_folder() {
    let mut harness = editor("chooser", Layout::Modern, vec![site("Web", "")], &[]);
    let data = harness.root.data();
    harness.click("Web");
    harness.click("…");
    let Some(Dialog::FolderChooser(chooser)) = &harness.app.dialog else {
        panic!("no folder chooser");
    };
    assert_eq!(chooser.path, text_of(&data));
    assert!(harness.has("Choose a folder"));
    assert!(harness.has("▸ projects"));
    assert!(!harness.has("▸ notes.txt"));

    harness.click("▸ projects");
    assert!(harness.has("▸ site"));
    harness.click("▸ site");
    assert!(harness.has("This folder has no subfolders."));
    harness.click(crate::ui::UP_LABEL);
    assert!(harness.has("▸ site"));
    harness.click("Choose this folder");
    assert!(harness.app.dialog.is_none());
    let projects = text_of(&data.join("projects"));
    assert_eq!(
        form_value(&harness, |form| form.local_path.clone()),
        projects
    );

    harness.click("…");
    let Some(Dialog::FolderChooser(chooser)) = &harness.app.dialog else {
        panic!("no folder chooser");
    };
    assert_eq!(chooser.path, projects);
    let input = harness.input_bounds(crate::ui::FOLDER_CHOOSER_PATH_ID);
    harness.fill_at(input.center(), &text_of(&data.join("missing")));
    harness.key(Named::Enter);
    assert!(
        harness
            .app
            .dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.can_confirm())
    );
    let cancel = harness.find_all("Cancel");
    harness.click_at(cancel.last().expect("no cancel button").center());
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        form_value(&harness, |form| form.local_path.clone()),
        projects
    );
    save(&mut harness);
    assert_eq!(stored(&harness)[0].local_path, projects);
}

#[test]
fn current_folders_are_taken_from_open_tabs() {
    let mut harness = editor("use-current", Layout::Modern, vec![saved_site("")], &[]);
    harness.store_keyring_secret(SITE_ID, password());
    harness.click("Web");
    let buttons = harness.find_all("Use current folder");
    assert_eq!(buttons.len(), 2);
    harness.click_at(buttons[0].center());
    assert_eq!(form_value(&harness, |form| form.remote_path.clone()), "");
    harness.click_at(buttons[1].center());
    assert_eq!(
        form_value(&harness, |form| form.local_path.clone()),
        text_of(&harness.root.data())
    );

    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Browser);
    let remote = harness.tab().path.clone();
    assert!(!remote.is_empty());
    harness.click("Sites");
    harness.click("Web");
    harness.click_nth("Use current folder", 0);
    assert_eq!(
        form_value(&harness, |form| form.remote_path.clone()),
        remote
    );
}

#[test]
fn connecting_reuses_the_local_tab_of_the_site_folder() {
    let (mut harness, projects) = connecting("local-tab", Layout::Modern);
    assert_eq!(harness.app.panes[0].tabs.len(), 1);

    harness.click("Sites");
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Browser);
    let pane = &harness.app.panes[0];
    assert_eq!(pane.tabs.len(), 3);
    assert!(matches!(pane.tabs[2].origin, TabOrigin::Site(_)));
    assert_eq!(pane.active, 2);
    assert_eq!(local_tabs_showing(&harness, 0, &projects), 1);

    harness.click("Sites");
    harness.double_click("Web");
    let pane = &harness.app.panes[0];
    assert_eq!(pane.tabs.len(), 4);
    assert_eq!(pane.active, 3);
    assert!(matches!(pane.tabs[3].origin, TabOrigin::Site(_)));
    assert_eq!(local_tabs_showing(&harness, 0, &projects), 1);
}

#[test]
fn classic_layouts_show_the_site_folder_in_the_other_pane() {
    let (mut harness, projects) = connecting("local-classic", Layout::Classic);
    let before = harness.app.panes[1].tabs.len();

    harness.click("Sites");
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Browser);
    assert_eq!(harness.app.panes[1].tabs.len(), before);
    assert_eq!(local_tabs_showing(&harness, 1, &projects), 1);
}
