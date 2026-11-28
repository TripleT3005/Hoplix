use hoplix_core::{
    ANONYMOUS_PASSWORD, ANONYMOUS_USER, Protocol, RECENT_FILE, SITES_FILE, SiteAuth, SiteList,
};

use super::*;
use crate::app::Page;
use crate::connect_form::AuthMethod;

// Constants

const HOST: &str = "ftp.example.test";
const CHECKBOX: &str = "Sign in anonymously";

// Helpers

fn anonymous_ftp(name: &str) -> Harness {
    let mut harness = Harness::new(name);
    harness.click("Connect");
    assert_eq!(harness.app.page, Page::Connect);
    harness.fill("Server", HOST);
    harness.fill("User name", "demo");
    harness.pick("Protocol", 1);
    harness.click(CHECKBOX);
    harness
}

fn remote_labels(harness: &Harness) -> Vec<String> {
    harness.app.panes[0]
        .tabs
        .iter()
        .filter_map(|tab| tab.file_system.label())
        .collect()
}

// Connect page

#[test]
fn the_option_is_offered_for_ftp_protocols_only() {
    let mut harness = Harness::new("anonymous-protocols");
    harness.click("Connect");
    assert!(!harness.has(CHECKBOX));
    for (option, protocol) in [
        (1, Protocol::Ftp),
        (2, Protocol::FtpsExplicit),
        (3, Protocol::FtpsImplicit),
    ] {
        harness.pick("Protocol", option);
        assert_eq!(harness.app.connect_form.protocol, protocol);
        assert!(harness.has(CHECKBOX));
    }
    for option in [0, 4, 5, 6, 7] {
        harness.pick("Protocol", option);
        assert!(!harness.has(CHECKBOX));
    }
}

#[test]
fn anonymous_sign_in_connects_without_a_password_and_resets_on_other_protocols() {
    let mut harness = anonymous_ftp("anonymous-connect");
    let form = &harness.app.connect_form;
    assert!(form.is_anonymous());
    assert_eq!(form.username, "demo");
    assert!(!form.uses_secret());
    assert!(!harness.has("Save password"));
    assert!(harness.contains("Nothing is saved."));

    harness.pick("Protocol", 2);
    assert!(harness.app.connect_form.is_anonymous());
    harness.pick("Protocol", 0);
    assert_eq!(harness.app.connect_form.method, AuthMethod::Password);
    assert!(harness.has("Sign in with"));
    harness.pick("Protocol", 1);
    assert!(!harness.app.connect_form.is_anonymous());
    harness.click(CHECKBOX);
    harness.click(CHECKBOX);
    assert!(!harness.app.connect_form.is_anonymous());
    assert_eq!(harness.app.connect_form.username, "demo");
    harness.click(CHECKBOX);

    harness.click("Connect");
    assert_eq!(harness.app.page, Page::Browser);
    assert_eq!(
        remote_labels(&harness),
        vec![format!("{ANONYMOUS_USER}@{HOST}")]
    );

    let recent = fs::read_to_string(harness.root.config().join(RECENT_FILE))
        .expect("recent.conf was not written");
    assert!(recent.contains("auth = anonymous"));
    assert!(!recent.contains(ANONYMOUS_PASSWORD));
    harness.click("Connect");
    assert!(harness.has("Anonymous"));
    harness.click(&format!("ftp://{ANONYMOUS_USER}@{HOST}"));
    assert!(harness.app.connect_form.is_anonymous());
    assert_eq!(harness.app.connect_form.host, HOST);
}

// Sites

#[test]
fn anonymous_sites_are_saved_without_a_secret_and_reload() {
    let mut harness = anonymous_ftp("anonymous-site");
    harness.click("Save as site");
    assert_eq!(harness.app.page, Page::Sites);
    assert!(harness.has(CHECKBOX));
    assert!(!harness.has("Save password"));
    harness.click("Save");

    let saved = SiteList::load(&harness.root.config())
        .expect("reading the sites failed")
        .sites;
    assert_eq!(saved.len(), 1);
    let site = &saved[0];
    assert_eq!(site.protocol, Protocol::Ftp);
    assert_eq!(site.auth, SiteAuth::Anonymous);
    assert_eq!(site.username, ANONYMOUS_USER);
    assert!(!site.save_secrets);
    assert!(site.saved_secret_names().is_empty());
    assert_eq!(harness.keyring_secret(&site.id), None);
    let file = fs::read_to_string(harness.root.config().join(SITES_FILE))
        .expect("reading the sites file failed");
    assert!(!file.contains(ANONYMOUS_PASSWORD));

    harness.restart();
    harness.click("Sites");
    harness.click(HOST);
    let form = harness.app.site_form.as_ref().expect("no site form");
    assert!(form.connection.is_anonymous());
    assert!(harness.has(CHECKBOX));
    harness.double_click(HOST);
    assert_eq!(harness.app.page, Page::Browser);
    assert_eq!(
        remote_labels(&harness),
        vec![format!("{ANONYMOUS_USER}@{HOST}")]
    );
    assert_eq!(harness.keyring_secret(&site.id), None);
}
