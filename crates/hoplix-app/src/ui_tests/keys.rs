use hoplix_core::{KeyInstall, SiteList, read_public_key};

use super::fakes::{fingerprint, password};
use super::*;
use crate::app::{Dialog, Page};
use crate::connect_form::AuthMethod;
use crate::key_tools::{
    KEY_CONFIRM_INPUT, KEY_FOLDER_INPUT, KEY_PASSPHRASE_INPUT, KEY_PASSWORD_INPUT,
};

// Constants

const HOST: &str = "files.example.test";
const SITE_ID: &str = "demo-web";
const KEY_NAME: &str = "hoplix_web_ed25519";

// Helpers

fn prepare(root: &TestRoot) {
    fs::write(
        root.config().join("known_hosts"),
        format!("{HOST}:22 {}\n", fingerprint(HOST)),
    )
    .expect("writing failed");
    write_files(&root.data(), &["projects/"]);
    let mut list = SiteList::default();
    list.upsert(hoplix_core::Site {
        id: SITE_ID.to_string(),
        host: HOST.to_string(),
        username: "demo".to_string(),
        save_secrets: true,
        ..hoplix_core::Site::new("Web")
    });
    list.save(&root.config()).expect("saving the sites failed");
}

fn site_editor(name: &str) -> Harness {
    let mut harness = Harness::start(name, Layout::Modern, prepare);
    harness.store_keyring_secret(SITE_ID, password());
    harness.click("Sites");
    harness.click("Web");
    assert!(harness.app.site_form.is_some());
    harness
}

fn fill_id(harness: &mut Harness, id: &str, text: &str) {
    let input = harness.input_bounds(id);
    harness.fill_at(input.center(), text);
}

fn keygen(harness: &Harness) -> &crate::key_tools::KeyGenDialog {
    match &harness.app.dialog {
        Some(Dialog::KeyGen(dialog)) => dialog,
        other => panic!("no key dialog: {other:?}"),
    }
}

fn copy_id(harness: &Harness) -> &crate::key_tools::CopyIdDialog {
    match &harness.app.dialog {
        Some(Dialog::CopyId(dialog)) => dialog,
        other => panic!("no upload dialog: {other:?}"),
    }
}

fn click_last(harness: &mut Harness, text: &str) {
    let found = harness.find_all(text);
    let target = *found
        .last()
        .unwrap_or_else(|| panic!("{text:?} not found in {:?}", harness.texts()));
    harness.click_at(target.center());
}

fn authorized_keys(harness: &Harness) -> String {
    fs::read_to_string(harness.root.remote().join(".ssh").join("authorized_keys"))
        .unwrap_or_default()
}

// Generation and upload

#[test]
fn a_generated_key_is_put_on_the_server_and_used_for_the_site() {
    let mut harness = site_editor("keys-site");
    harness.click("Generate…");
    let ssh_folder = harness.root.data().join(".ssh");
    let dialog = keygen(&harness);
    assert_eq!(dialog.folder, text_of(&ssh_folder));
    assert_eq!(dialog.name, KEY_NAME);
    assert_eq!(dialog.comment, format!("demo@{HOST}"));
    assert!(harness.has("Generate SSH key"));

    let passphrase = test_password();
    fill_id(&mut harness, KEY_PASSPHRASE_INPUT, &passphrase);
    fill_id(&mut harness, KEY_CONFIRM_INPUT, &test_password());
    assert!(harness.has("The passphrases do not match."));
    assert!(!keygen(&harness).can_confirm());
    fill_id(&mut harness, KEY_CONFIRM_INPUT, &passphrase);
    assert!(!harness.has("The passphrases do not match."));
    harness.click("Generate key");

    let private = ssh_folder.join(KEY_NAME);
    let public = ssh_folder.join(format!("{KEY_NAME}.pub"));
    let generated = keygen(&harness)
        .generated
        .clone()
        .expect("no key was generated");
    assert!(private.is_file() && public.is_file());
    assert!(keygen(&harness).passphrase.is_empty());
    let pem = fs::read_to_string(&private).expect("reading failed");
    assert!(pem.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
    assert!(!pem.contains(&passphrase));
    assert_eq!(
        read_public_key(&public).expect("no public key").fingerprint,
        generated.fingerprint
    );
    assert!(harness.has("The Ed25519 key was created."));
    assert!(harness.has(&generated.fingerprint));
    assert!(harness.has("Close"));
    assert_eq!(
        harness
            .app
            .site_form
            .as_ref()
            .map(|form| form.connection.key_path.clone()),
        Some(String::new())
    );

    click_last(&mut harness, "Put public key on server…");
    let dialog = copy_id(&harness);
    assert_eq!(dialog.public_path, text_of(&public));
    assert_eq!(
        dialog.fingerprint.as_deref(),
        Some(generated.fingerprint.as_str())
    );
    assert!(
        dialog.password == password(),
        "the dialog did not take over the site password"
    );
    assert!(harness.has(&format!(
        "Hoplix signs in to demo@{HOST} once and adds the public key to ~/.ssh/authorized_keys. Other keys stay as they are."
    )));
    let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHU/GhR6ItL/8M2jwMIlw1i5dOL4nQC3kbAm1wk9KY9q demo@other";
    fs::create_dir_all(harness.root.remote().join(".ssh")).expect("creating failed");
    fs::write(
        harness.root.remote().join(".ssh").join("authorized_keys"),
        other,
    )
    .expect("writing failed");
    harness.click("Put key on server");
    assert_eq!(copy_id(&harness).installed, Some(KeyInstall::Added));
    assert!(copy_id(&harness).password.is_empty());
    assert_eq!(
        authorized_keys(&harness),
        format!("{other}\n{}\n", generated.public_line)
    );
    assert!(harness.has(&format!("The public key was added on demo@{HOST}.")));

    harness.click("Sign in with this key");
    assert!(harness.app.dialog.is_none());
    let form = &harness
        .app
        .site_form
        .as_ref()
        .expect("no site form")
        .connection;
    assert_eq!(form.method, AuthMethod::KeyFile);
    assert_eq!(form.key_path, text_of(&private));

    harness.click("Put public key on server…");
    assert_eq!(copy_id(&harness).public_path, text_of(&public));
    assert!(copy_id(&harness).uses_key);
    harness.click("Put key on server");
    assert_eq!(
        copy_id(&harness).installed,
        Some(KeyInstall::AlreadyPresent)
    );
    assert!(harness.has(&format!(
        "The public key is already on demo@{HOST}. Nothing was changed."
    )));
    assert!(!harness.has("Sign in with this key"));
    harness.click("Close");
    assert!(harness.app.dialog.is_none());
    assert_eq!(
        authorized_keys(&harness),
        format!("{other}\n{}\n", generated.public_line)
    );
}

#[test]
fn existing_keys_are_only_replaced_after_confirming() {
    let mut harness = site_editor("keys-existing");
    let ssh_folder = harness.root.data().join(".ssh");
    write_files(&ssh_folder, &[KEY_NAME]);
    harness.click("Generate…");
    assert!(harness.contains("These files exist already:"));
    assert!(!keygen(&harness).can_confirm());
    harness.click("Generate key");
    assert!(keygen(&harness).generated.is_none());
    assert!(
        fs::read_to_string(ssh_folder.join(KEY_NAME)).expect("reading failed") == KEY_NAME,
        "the existing key was replaced without confirming"
    );

    harness.click("Replace the existing files");
    harness.click("Generate key");
    assert!(keygen(&harness).generated.is_some());
    assert_ne!(
        fs::read_to_string(ssh_folder.join(KEY_NAME)).expect("reading failed"),
        KEY_NAME
    );
}

#[test]
fn a_failed_generation_keeps_the_passphrase() {
    let mut harness = site_editor("keys-retry");
    harness.click("Generate…");
    let blocked = harness.root.data().join("blocked");
    fs::write(&blocked, "not a folder").expect("writing failed");
    fill_id(&mut harness, KEY_FOLDER_INPUT, &text_of(&blocked));
    let passphrase = test_password();
    fill_id(&mut harness, KEY_PASSPHRASE_INPUT, &passphrase);
    fill_id(&mut harness, KEY_CONFIRM_INPUT, &passphrase);
    harness.click("Generate key");
    assert!(keygen(&harness).error.is_some());
    assert!(keygen(&harness).generated.is_none());
    assert!(
        keygen(&harness).passphrase == passphrase,
        "the passphrase was not kept"
    );
    assert!(
        keygen(&harness).confirm == passphrase,
        "the confirmation was not kept"
    );

    let folder = text_of(&harness.root.data().join("projects"));
    fill_id(&mut harness, KEY_FOLDER_INPUT, &folder);
    harness.click("Generate key");
    assert!(keygen(&harness).generated.is_some());
    assert!(keygen(&harness).passphrase.is_empty());
    assert!(keygen(&harness).confirm.is_empty());
}

#[test]
fn the_key_folder_is_chosen_in_the_folder_chooser() {
    let mut harness = site_editor("keys-folder");
    harness.click("Generate…");
    let data = text_of(&harness.root.data());
    fill_id(&mut harness, KEY_FOLDER_INPUT, &data);
    click_last(&mut harness, "…");
    assert!(matches!(harness.app.dialog, Some(Dialog::FolderChooser(_))));
    harness.click("▸ projects");
    harness.click("Choose this folder");
    let projects = text_of(&harness.root.data().join("projects"));
    assert_eq!(keygen(&harness).folder, projects);

    click_last(&mut harness, "…");
    let cancel = harness.find_all("Cancel");
    harness.click_at(cancel.last().expect("no cancel button").center());
    assert_eq!(keygen(&harness).folder, projects);
    harness.click("Generate key");
    assert!(
        harness
            .root
            .data()
            .join("projects")
            .join(format!("{KEY_NAME}.pub"))
            .is_file()
    );
}

#[test]
fn uploads_report_unknown_servers_and_wrong_passwords() {
    let mut harness = Harness::start("keys-connect", Layout::Modern, |root| {
        write_files(&root.data(), &[".ssh/"]);
    });
    harness.click("Connect");
    assert_eq!(harness.app.page, Page::Connect);
    harness.fill("Server", HOST);
    harness.fill("User name", "demo");
    harness.click("Generate…");
    assert_eq!(keygen(&harness).name, "hoplix_files_example_test_ed25519");
    harness.click("Generate key");
    click_last(&mut harness, "Put public key on server…");
    assert!(copy_id(&harness).password.is_empty());
    assert!(!copy_id(&harness).can_confirm());
    fill_id(&mut harness, KEY_PASSWORD_INPUT, &test_password());
    harness.click("Put key on server");
    assert!(harness.has("Unknown server"));
    assert!(harness.has(&fingerprint(HOST)));
    harness.key(iced::keyboard::key::Named::Escape);
    assert!(copy_id(&harness).error.is_none());
    assert!(copy_id(&harness).can_confirm());
    assert!(authorized_keys(&harness).is_empty());

    harness.click("Put key on server");
    harness.click("Trust once");
    assert!(copy_id(&harness).installed.is_none());
    assert!(harness.contains("Sign-in failed for demo@files.example.test"));
    assert!(authorized_keys(&harness).is_empty());
    assert!(!harness.root.config().join("known_hosts").exists());
    fill_id(&mut harness, KEY_PASSWORD_INPUT, password());
    harness.click("Put key on server");
    assert_eq!(copy_id(&harness).installed, Some(KeyInstall::Added));
    harness.click("Sign in with this key");
    assert_eq!(harness.app.connect_form.method, AuthMethod::KeyFile);
    assert!(
        harness
            .app
            .connect_form
            .key_path
            .ends_with("hoplix_files_example_test_ed25519")
    );
}

#[test]
fn always_trusting_during_an_upload_remembers_the_server() {
    let mut harness = Harness::start("keys-always", Layout::Modern, |root| {
        write_files(&root.data(), &[".ssh/"]);
    });
    harness.click("Connect");
    harness.fill("Server", HOST);
    harness.fill("User name", "demo");
    harness.click("Generate…");
    harness.click("Generate key");
    click_last(&mut harness, "Put public key on server…");
    fill_id(&mut harness, KEY_PASSWORD_INPUT, password());
    harness.click("Put key on server");
    harness.click("Always trust");
    assert_eq!(copy_id(&harness).installed, Some(KeyInstall::Added));
    assert!(copy_id(&harness).password.is_empty());
    let known = fs::read_to_string(harness.root.config().join("known_hosts"))
        .expect("the server key was not saved");
    assert!(known.contains(&fingerprint(HOST)));
    assert_eq!(harness.app.page, Page::Connect);
    assert!(!harness.app.connect_form.connecting);
}

#[test]
fn late_upload_results_do_not_open_a_question() {
    use crate::key_tools::{KeyMessage, KeyTarget};

    let mut harness = site_editor("keys-late");
    harness.send(Message::Key(KeyMessage::OpenCopy(KeyTarget::Site)));
    assert!(!copy_id(&harness).busy);
    let error = hoplix_core::Error::new(hoplix_core::ErrorKind::UnknownHostKey, fingerprint(HOST))
        .at_address(HOST, 22);
    harness.send(Message::Key(KeyMessage::Copied(Err(error))));
    assert!(copy_id(&harness).error.is_none());
}

#[test]
fn key_dialogs_fit_narrow_windows() {
    let mut harness = site_editor("keys-narrow");
    harness.resize(Size::new(760.0, 560.0));
    harness.click("Generate…");
    for label in [
        "Folder",
        "File name",
        "Comment",
        "Passphrase",
        "Repeat passphrase",
    ] {
        let bounds = harness.bounds(label);
        assert!(bounds.y + bounds.height <= 560.0, "{label} is cut off");
    }
    let generate = harness.bounds("Generate key");
    assert!(generate.x + generate.width <= 760.0 && generate.y + generate.height <= 560.0);
}

// Real server

fn server_variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn server_params(authentication: hoplix_core::Authentication) -> hoplix_core::ConnectionParams {
    hoplix_core::ConnectionParams {
        protocol: hoplix_core::Protocol::Sftp,
        host: server_variable("HOPLIX_TEST_SFTP_HOST"),
        port: server_variable("HOPLIX_TEST_SFTP_PORT")
            .parse()
            .expect("invalid port"),
        username: server_variable("HOPLIX_TEST_SFTP_USER"),
        authentication,
    }
}

fn server_password() -> hoplix_core::Authentication {
    hoplix_core::Authentication::Password(server_variable("HOPLIX_TEST_SFTP_PASSWORD"))
}

async fn remove_server_key(config: std::path::PathBuf, data: String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let trust_store = hoplix_core::TrustStore::in_directory(&config);
    let file_system = hoplix_core::connect(&server_params(server_password()), &trust_store, None)
        .await
        .expect("connecting failed");
    let home = file_system.home().await.expect("no home folder");
    let path = file_system.join(&file_system.join(&home, ".ssh"), "authorized_keys");
    let mut text = String::new();
    file_system
        .open_read(&path, 0)
        .await
        .expect("opening failed")
        .read_to_string(&mut text)
        .await
        .expect("reading failed");
    let kept: String = text
        .lines()
        .filter(|line| !line.contains(&data))
        .map(|line| format!("{line}\n"))
        .collect();
    let mut writer = file_system
        .open_write(&path, 0)
        .await
        .expect("opening failed");
    writer
        .write_all(kept.as_bytes())
        .await
        .expect("writing failed");
    writer.shutdown().await.expect("closing failed");
    file_system.close().await;
}

#[test]
#[ignore = "needs an SFTP server, see HOPLIX_TEST_SFTP_* variables"]
fn a_generated_key_signs_in_to_a_real_server() {
    for encrypted in [false, true] {
        let host = server_variable("HOPLIX_TEST_SFTP_HOST");
        let port = server_variable("HOPLIX_TEST_SFTP_PORT");
        let mut harness = Harness::start("keys-real", Layout::Modern, |root| {
            let mut list = SiteList::default();
            list.upsert(hoplix_core::Site {
                id: SITE_ID.to_string(),
                host: host.clone(),
                port: port.parse().expect("invalid port"),
                username: server_variable("HOPLIX_TEST_SFTP_USER"),
                ..hoplix_core::Site::new("Web")
            });
            list.save(&root.config()).expect("saving the sites failed");
        });
        harness.app.services.connector = crate::app::Services::default().connector;
        harness.click("Sites");
        harness.click("Web");

        harness.click("Generate…");
        let passphrase = test_password();
        if encrypted {
            fill_id(&mut harness, KEY_PASSPHRASE_INPUT, &passphrase);
            fill_id(&mut harness, KEY_CONFIRM_INPUT, &passphrase);
        }
        harness.click("Generate key");
        let generated = keygen(&harness).generated.clone().expect("no key");
        let data = generated
            .public_line
            .split(' ')
            .nth(1)
            .expect("no key data")
            .to_string();
        click_last(&mut harness, "Put public key on server…");
        fill_id(
            &mut harness,
            KEY_PASSWORD_INPUT,
            &server_variable("HOPLIX_TEST_SFTP_PASSWORD"),
        );
        harness.click("Put key on server");
        harness.click("Always trust");
        let installed = copy_id(&harness).installed;
        let error = copy_id(&harness).error.clone();
        if installed == Some(KeyInstall::Added) {
            harness.click("Sign in with this key");
            if encrypted {
                harness.fill("Key passphrase (optional)", &passphrase);
            }
            harness.scroll(crate::ui::EDITOR_SCROLL_ID, 4000.0);
            harness.click("Save and connect");
        }
        let connected = harness.app.panes.iter().any(|pane| {
            pane.tabs.iter().any(|tab| {
                tab.file_system
                    .label()
                    .is_some_and(|label| label.contains(&host))
            })
        });
        let form_error = harness.app.connect_form.error.clone();
        harness.wait_for(remove_server_key(harness.root.config(), data));
        assert_eq!(installed, Some(KeyInstall::Added), "{error:?}");
        assert!(connected, "signing in with the key failed: {form_error:?}");
    }
}

// Screenshots

fn save_shot(harness: &mut Harness, folder: &std::path::Path, name: &str) {
    let (width, height, rgba) = harness.screenshot();
    fs::write(folder.join(format!("{name}-{width}x{height}.rgba")), rgba)
        .expect("writing the screenshot failed");
}

#[test]
#[ignore = "writes screenshots to HOPLIX_SHOT_DIR, keys to HOPLIX_SHOT_HOME or a temp folder"]
fn key_dialog_screenshots() {
    use crate::key_tools::{KeyMessage, KeyTarget};
    use crate::settings::ThemePreference;

    let output = PathBuf::from(server_variable("HOPLIX_SHOT_DIR"));
    let home = std::env::var_os("HOPLIX_SHOT_HOME").map_or_else(
        || std::env::temp_dir().join("hoplix-key-shots"),
        PathBuf::from,
    );
    fs::create_dir_all(&home).expect("creating the key folder failed");
    for language in ["en", "de"] {
        for theme in [ThemePreference::Light, ThemePreference::Dark] {
            for size in [Size::new(1280.0, 860.0), Size::new(760.0, 560.0)] {
                let _ = fs::remove_dir_all(home.join(".ssh"));
                let mut harness = Harness::start("keys-shots", Layout::Modern, prepare);
                harness.store_keyring_secret(SITE_ID, password());
                Settings {
                    language: Some(language.to_string()),
                    theme,
                    layout: Layout::Modern,
                    ..Settings::default()
                }
                .save(&harness.root.config())
                .expect("saving the settings failed");
                harness.restart();
                harness.app.services.local = fakes::Folder::local(&home);
                harness.resize(size);
                harness.send(Message::ShowPage(Page::Sites));
                harness.send(Message::SiteSelected(crate::app::SiteSelection::Site(
                    SITE_ID.to_string(),
                )));
                let tag = format!(
                    "{language}-{}",
                    if theme == ThemePreference::Dark {
                        "dark"
                    } else {
                        "light"
                    }
                );
                save_shot(&mut harness, &output, &format!("editor-{tag}"));
                harness.send(Message::Key(KeyMessage::OpenGenerate(KeyTarget::Site)));
                let passphrase = test_password();
                harness.send(Message::Key(KeyMessage::Passphrase(
                    passphrase.clone().into(),
                )));
                harness.send(Message::Key(KeyMessage::Confirm(passphrase.into())));
                save_shot(&mut harness, &output, &format!("keygen-{tag}"));
                harness.send(Message::DialogConfirmed);
                save_shot(&mut harness, &output, &format!("keygen-done-{tag}"));
                harness.send(Message::DialogConfirmed);
                save_shot(&mut harness, &output, &format!("copy-{tag}"));
                harness.send(Message::DialogConfirmed);
                save_shot(&mut harness, &output, &format!("copy-done-{tag}"));
            }
        }
    }
}
