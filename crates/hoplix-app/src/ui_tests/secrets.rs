use std::sync::OnceLock;

use hoplix_core::{Protocol, SecretBackend, Site, SiteAuth, SiteList, Vault, secret_name};
use iced::keyboard::key::Named;

use super::fakes::{fingerprint, password};
use super::*;
use crate::app::{Dialog, MasterMode, Page};

// Constants

const HOST: &str = "files.example.test";

// Helpers

fn master() -> &'static str {
    static MASTER: OnceLock<String> = OnceLock::new();
    MASTER.get_or_init(test_password)
}

fn prepare(root: &TestRoot, vault: bool) -> String {
    fs::write(
        root.config().join("known_hosts"),
        format!("{HOST}:22 {}\n", fingerprint(HOST)),
    )
    .expect("writing failed");
    let site = Site {
        host: HOST.to_string(),
        username: "demo".to_string(),
        save_secrets: true,
        ..Site::new("Web")
    };
    let mut list = SiteList::default();
    list.upsert(site.clone());
    list.save(&root.config()).expect("saving the sites failed");
    if vault {
        let mut vault = Vault::create_with_iterations(&root.config(), master(), 1_000)
            .expect("creating the vault failed");
        vault
            .set(&secret_name(&site.id), password())
            .expect("storing failed");
    }
    site.id
}

fn with_vault(name: &str) -> (Harness, String) {
    let mut id = String::new();
    let harness = Harness::start(name, Layout::Modern, |root| id = prepare(root, true));
    assert_eq!(harness.app.secret_backend, SecretBackend::Vault);
    (harness, id)
}

fn master_mode(harness: &Harness) -> Option<MasterMode> {
    match &harness.app.dialog {
        Some(Dialog::MasterPassword { mode, .. }) => Some(*mode),
        _ => None,
    }
}

fn confirm_input(harness: &mut Harness, text: &str) {
    let inputs = harness.inputs();
    let input = *inputs.last().expect("no confirm input");
    harness.fill_at(input.center(), text);
}

// Master password

#[test]
fn a_master_password_moves_keyring_secrets_into_the_vault() {
    let mut id = String::new();
    let mut harness = Harness::start("vault-create", Layout::Modern, |root| {
        id = prepare(root, false);
    });
    harness.store_keyring_secret(&id, password());
    harness.click("Settings");
    harness.pick_of("Saved passwords", 1, 2);
    assert_eq!(master_mode(&harness), Some(MasterMode::Create));
    assert!(harness.has("Set a master password"));

    let chosen = test_password();
    harness.type_text(&chosen);
    confirm_input(&mut harness, &test_password());
    assert!(harness.has("The passwords do not match."));
    harness.key(Named::Enter);
    assert_eq!(master_mode(&harness), Some(MasterMode::Create));

    confirm_input(&mut harness, &chosen);
    assert!(!harness.has("The passwords do not match."));
    harness.click("Set master password");
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.secret_backend, SecretBackend::Vault);
    assert!(harness.has("Saved passwords are now protected by your master password."));
    assert!(harness.has("Change master password"));
    assert!(
        harness.keyring_secret(&id).is_none(),
        "the password is still in the keyring"
    );
    let vault = Vault::unlock(&harness.root.config(), &chosen).expect("vault missing");
    assert!(
        vault.get(&secret_name(&id)).expect("readable").as_deref() == Some(password()),
        "the vault did not get the password"
    );
}

#[test]
fn wrong_master_passwords_are_rejected_before_connecting() {
    let (mut harness, _) = with_vault("vault-unlock");
    harness.click("Sites");
    harness.double_click("Web");
    assert_eq!(master_mode(&harness), Some(MasterMode::Unlock));
    assert!(harness.has("Unlock saved passwords"));
    harness.type_text(&test_password());
    harness.key(Named::Enter);
    assert_eq!(master_mode(&harness), Some(MasterMode::Unlock));
    assert!(harness.has("The master password is wrong."));
    assert!(harness.app.vault.is_none());

    harness.type_text(master());
    assert!(!harness.has("The master password is wrong."));
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.vault.is_some());
    assert_eq!(harness.app.page, Page::Browser);
    assert!(harness.has("Web: remote"));
}

#[test]
fn saving_a_password_into_a_locked_vault_asks_to_unlock() {
    let (mut harness, id) = with_vault("vault-store");
    harness.click("Sites");
    harness.click("Web");
    let changed = test_password();
    harness.fill("Password", &changed);
    harness.click("Save and connect");
    assert_eq!(master_mode(&harness), Some(MasterMode::Unlock));
    harness.type_text(master());
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.pending.is_none());
    let vault = Vault::unlock(&harness.root.config(), master()).expect("unlock failed");
    assert!(
        vault.get(&secret_name(&id)).expect("readable").as_deref() == Some(changed.as_str()),
        "the vault did not get the changed password"
    );
}

#[test]
fn cancelling_the_unlock_dialog_keeps_everything_locked() {
    let (mut harness, _) = with_vault("vault-cancel");
    harness.click("Sites");
    harness.double_click("Web");
    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.pending.is_none());
    assert!(harness.app.vault.is_none());
    assert_eq!(harness.app.page, Page::Sites);
}

#[test]
fn short_master_passwords_get_a_hint_but_are_allowed() {
    let mut id = String::new();
    let mut harness = Harness::start("vault-short", Layout::Modern, |root| {
        id = prepare(root, false);
    });
    harness.click("Settings");
    harness.pick_of("Saved passwords", 1, 2);
    assert_eq!(master_mode(&harness), Some(MasterMode::Create));
    assert!(!harness.contains("Passwords shorter than 12 characters"));
    let short = short_test_password();
    harness.type_text(&short);
    confirm_input(&mut harness, &short);
    assert!(harness.contains("Passwords shorter than 12 characters are easy to crack"));
    assert!(harness.app.dialog.as_ref().is_some_and(Dialog::can_confirm));
    let password_input = harness.inputs()[0];
    harness.fill_at(password_input.center(), &test_password());
    assert!(!harness.contains("Passwords shorter than 12 characters"));
}

#[test]
fn the_master_password_can_be_changed() {
    let (mut harness, id) = with_vault("vault-change");
    harness.click("Settings");
    harness.click("Change master password");
    assert_eq!(master_mode(&harness), Some(MasterMode::Unlock));
    harness.type_text(master());
    harness.key(Named::Enter);
    assert_eq!(master_mode(&harness), Some(MasterMode::Change));
    let renewed = test_password();
    harness.type_text(&renewed);
    confirm_input(&mut harness, &renewed);
    harness.click_topmost("Change");
    assert!(harness.app.dialog.is_none());
    assert!(harness.has("The master password has been changed."));
    assert!(Vault::unlock(&harness.root.config(), master()).is_err());
    let vault = Vault::unlock(&harness.root.config(), &renewed).expect("unlock failed");
    assert!(
        vault.get(&secret_name(&id)).expect("readable").as_deref() == Some(password()),
        "the vault did not get the password"
    );
}

#[test]
fn switching_back_moves_secrets_into_the_keyring() {
    let (mut harness, id) = with_vault("vault-keyring");
    harness.click("Settings");
    harness.pick_of("Saved passwords", 0, 2);
    assert_eq!(master_mode(&harness), Some(MasterMode::Unlock));
    harness.type_text(master());
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.secret_backend, SecretBackend::Keyring);
    assert!(harness.has("Saved passwords are now kept in the system keyring."));
    assert!(!Vault::exists(&harness.root.config()));
    assert!(
        harness.keyring_secret(&id).as_deref() == Some(password()),
        "the keyring did not get the password"
    );
}

// Unavailable keyring

fn stored_site(harness: &Harness) -> Site {
    SiteList::load(&harness.root.config())
        .expect("reading the sites failed")
        .sites
        .remove(0)
}

fn keyring_available(harness: &Harness, available: bool) {
    harness.app.services.keyring.set_available(available);
}

fn without_saved_password(name: &str) -> Harness {
    let mut harness = Harness::start(name, Layout::Modern, |root| {
        let id = prepare(root, false);
        let mut list = SiteList::load(&root.config()).expect("reading the sites failed");
        if let Some(site) = list.sites.iter_mut().find(|site| site.id == id) {
            site.save_secrets = false;
        }
        list.save(&root.config()).expect("saving the sites failed");
    });
    assert_eq!(harness.app.secret_backend, SecretBackend::Keyring);
    harness.click("Sites");
    harness
}

#[test]
fn failed_keyring_saves_do_not_claim_a_saved_password() {
    let mut harness = without_saved_password("keyring-save-failed");
    keyring_available(&harness, false);
    harness.click("Web");
    harness.fill("Password", password());
    harness.click("Save password");
    harness.click("Save");
    assert!(harness.contains("The password for “Web” could not be saved"));
    assert!(harness.contains("Encrypted with a master password"));
    assert!(!stored_site(&harness).save_secrets);
    let form = harness.app.site_form.as_ref().expect("editor closed");
    assert!(!form.had_secret);
    assert!(!form.connection.save_password);

    harness.click("Back");
    harness.click("Sites");
    harness.click("Web");
    let form = harness.app.site_form.as_ref().expect("editor closed");
    assert!(!form.had_secret && !form.connection.save_password);

    keyring_available(&harness, true);
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Connect);
    assert!(harness.app.connect_form.password.is_empty());
    harness.click("Save password");
    harness.fill("Password", password());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);
    let site = stored_site(&harness);
    assert!(site.save_secrets);
    assert!(
        harness.keyring_secret(&site.id).as_deref() == Some(password()),
        "the keyring did not get the password"
    );
    assert!(!harness.contains("could not be saved"));
    assert_eq!(harness.app.notice, None);
}

#[test]
fn other_notices_stay_when_a_later_save_succeeds() {
    let mut harness = without_saved_password("keyring-other-notice");
    keyring_available(&harness, false);
    harness.click("Web");
    harness.fill("Password", password());
    harness.click("Save password");
    harness.click("Save");
    assert!(harness.contains("could not be saved"));
    harness.app.notice = Some("Something else happened".to_string());
    keyring_available(&harness, true);
    harness.click("Save password");
    harness.fill("Password", password());
    harness.click("Save");
    assert!(stored_site(&harness).save_secrets);
    assert_eq!(
        harness.app.notice.as_deref(),
        Some("Something else happened")
    );
}

#[test]
fn failed_keyring_saves_while_connecting_untick_the_saved_password() {
    let mut harness = without_saved_password("keyring-connect-failed");
    keyring_available(&harness, false);
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Connect);
    harness.click("Save password");
    harness.fill("Password", password());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);
    assert!(harness.contains("The password for “Web” could not be saved"));
    assert!(!stored_site(&harness).save_secrets);
}

#[test]
fn unreadable_keyrings_ask_for_the_password_and_keep_it_saved() {
    let mut id = String::new();
    let mut harness = Harness::start("keyring-read-failed", Layout::Modern, |root| {
        id = prepare(root, false);
    });
    harness.store_keyring_secret(&id, password());
    keyring_available(&harness, false);
    harness.click("Sites");
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Connect);
    assert!(harness.contains("The password could not be saved or read"));
    assert!(harness.contains("Encrypted with a master password"));
    assert!(harness.app.connect_form.password.is_empty());
    assert!(harness.app.connect_form.save_password);
    assert!(stored_site(&harness).save_secrets);

    keyring_available(&harness, true);
    harness.fill("Password", password());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);
    assert!(harness.has("Web: remote"));
    assert!(stored_site(&harness).save_secrets);
    assert!(
        harness.keyring_secret(&id).as_deref() == Some(password()),
        "the keyring did not get the password"
    );
}

#[test]
fn missing_keyring_entries_no_longer_count_as_saved() {
    let mut harness = Harness::start("keyring-missing", Layout::Modern, |root| {
        prepare(root, false);
    });
    harness.click("Sites");
    harness.click("Web");
    assert!(
        harness
            .app
            .site_form
            .as_ref()
            .is_some_and(|form| form.had_secret)
    );
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Connect);
    assert!(!stored_site(&harness).save_secrets);
    assert!(harness.app.connect_form.save_password);
    let form = harness.app.site_form.as_ref().expect("editor closed");
    assert!(!form.had_secret && !form.connection.save_password);
}

#[test]
fn a_master_password_works_while_the_keyring_is_unavailable() {
    let mut id = String::new();
    let mut harness = Harness::start("keyring-vault", Layout::Modern, |root| {
        id = prepare(root, false);
    });
    harness.store_keyring_secret(&id, password());
    keyring_available(&harness, false);
    harness.click("Settings");
    harness.pick_of("Saved passwords", 1, 2);
    let chosen = test_password();
    harness.type_text(&chosen);
    confirm_input(&mut harness, &chosen);
    harness.click("Set master password");
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.secret_backend, SecretBackend::Vault);
    assert!(harness.contains("1 could not be read from the system keyring"));
    assert!(!stored_site(&harness).save_secrets);

    harness.click("Back");
    harness.click("Sites");
    harness.double_click("Web");
    assert_eq!(harness.app.page, Page::Connect);
    harness.click("Save password");
    harness.fill("Password", password());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);
    let vault = Vault::unlock(&harness.root.config(), &chosen).expect("vault missing");
    assert!(
        vault.get(&secret_name(&id)).expect("readable").as_deref() == Some(password()),
        "the vault did not get the password"
    );
}

// Sign-in methods

fn with_key_file(root: &TestRoot, id: &str) {
    let mut list = SiteList::load(&root.config()).expect("reading the sites failed");
    if let Some(site) = list.sites.iter_mut().find(|site| site.id == id) {
        site.auth = SiteAuth::KeyFile;
        site.key_path = text_of(&root.data().join("id_ed25519"));
    }
    list.save(&root.config()).expect("saving the sites failed");
}

fn keeps_saved_secret(harness: &Harness) -> bool {
    harness
        .app
        .site_form
        .as_ref()
        .is_some_and(crate::site_form::SiteForm::keeps_saved_secret)
}

#[test]
fn a_saved_passphrase_is_not_sent_as_password_after_switching_the_sign_in() {
    let mut id = String::new();
    let mut harness = Harness::start("switch-sign-in", Layout::Modern, |root| {
        id = prepare(root, false);
        with_key_file(root, &id);
    });
    harness.store_keyring_secret(&id, password());
    harness.click("Sites");
    harness.click("Web");
    assert!(keeps_saved_secret(&harness));
    harness.pick("Sign in with", 0);
    assert!(!keeps_saved_secret(&harness));
    harness.click("Save and connect");
    assert_eq!(harness.app.page, Page::Connect);
    assert!(harness.app.connect_form.password.is_empty());
    let site = stored_site(&harness);
    assert_eq!(site.auth, SiteAuth::Password);
    assert!(!site.save_secrets);
    assert!(
        harness.keyring_secret(&id).is_none(),
        "the password was not forgotten"
    );
}

#[test]
fn a_locked_vault_does_not_offer_a_passphrase_as_ftp_password() {
    let mut id = String::new();
    let mut harness = Harness::start("switch-sign-in-vault", Layout::Modern, |root| {
        id = prepare(root, true);
        with_key_file(root, &id);
    });
    harness.click("Sites");
    harness.click("Web");
    assert!(keeps_saved_secret(&harness));
    harness.pick("Protocol", 1);
    assert!(
        harness
            .app
            .site_form
            .as_ref()
            .is_some_and(|form| form.connection.protocol == Protocol::Ftp)
    );
    assert!(!keeps_saved_secret(&harness));
    harness.click("Save and connect");
    assert_eq!(master_mode(&harness), None);
    assert_eq!(harness.app.page, Page::Connect);
    assert_eq!(harness.app.connect_form.protocol, Protocol::Ftp);
    assert!(harness.app.connect_form.password.is_empty());
    assert!(!stored_site(&harness).save_secrets);

    harness.click("Back");
    harness.click("Settings");
    harness.click("Change master password");
    harness.type_text(master());
    harness.key(Named::Enter);
    assert_eq!(master_mode(&harness), Some(MasterMode::Change));
    let vault = Vault::unlock(&harness.root.config(), master()).expect("unlock failed");
    assert!(
        vault.get(&secret_name(&id)).expect("readable").is_none(),
        "the password was not forgotten"
    );
}

// Retired protocols

#[test]
fn s3_sites_stay_hidden_with_their_saved_passwords() {
    const S3_SITE: &str = "[site]\nid = s3a\nname = Media\nprotocol = s3\nhost = s3.example.test\nusername = demo-access\ns3_bucket = demo-media\nsave_secrets = true\n";
    let s3_secret = test_password();
    let mut harness = Harness::start("vault-retired", Layout::Modern, |root| {
        prepare(root, true);
        let path = root.config().join(hoplix_core::SITES_FILE);
        let mut text = fs::read_to_string(&path).expect("sites missing");
        text.push_str(S3_SITE);
        fs::write(&path, text).expect("writing failed");
        let mut vault = Vault::unlock(&root.config(), master()).expect("vault missing");
        vault
            .set(&secret_name("s3a"), &s3_secret)
            .expect("storing failed");
    });
    assert!(harness.contains("Saved sites that use S3 (1) are hidden"));
    harness.click("Sites");
    assert!(harness.has("Web") && !harness.has("Media"));
    harness.double_click("Web");
    harness.type_text(master());
    harness.key(Named::Enter);
    assert_eq!(harness.app.page, Page::Browser);

    let vault = Vault::unlock(&harness.root.config(), master()).expect("vault missing");
    assert!(
        vault.get(&secret_name("s3a")).expect("readable") == Some(s3_secret),
        "the hidden S3 site lost its secret"
    );
    let saved = fs::read_to_string(harness.root.config().join(hoplix_core::SITES_FILE))
        .expect("sites missing");
    assert!(saved.contains("protocol = s3") && saved.contains("s3_bucket = demo-media"));
}
