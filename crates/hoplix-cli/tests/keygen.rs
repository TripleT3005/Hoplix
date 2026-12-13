//! Runs `hoplix-cli` itself, because only a child process can get an empty environment variable.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

// Constants

const PASSPHRASE_VARIABLE: &str = "HOPLIX_TEST_KEY_PASSPHRASE";

// Helpers

fn temporary_directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("hoplix-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating the test directory failed");
    directory
}

fn keygen(directory: &Path, passphrase: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hoplix-cli"))
        .args(["keygen", "--comment", "demo@test", "--passphrase-env"])
        .arg(PASSPHRASE_VARIABLE)
        .arg(directory.join("id_test"))
        .env(PASSPHRASE_VARIABLE, passphrase)
        .env("HOPLIX_CONFIG_DIR", directory)
        .output()
        .expect("hoplix-cli did not start")
}

// Key passphrases

#[test]
fn an_empty_passphrase_variable_creates_no_key() {
    let directory = temporary_directory("keygen-empty");
    let output = keygen(&directory, "");
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("the environment variable for the key passphrase is empty"),
        "{message}"
    );
    assert!(!directory.join("id_test").exists());
    assert!(!directory.join("id_test.pub").exists());

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before 1970")
        .as_nanos();
    let output = keygen(&directory, &format!("passphrase-{nanos}"));
    assert!(output.status.success());
    assert!(directory.join("id_test").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}
