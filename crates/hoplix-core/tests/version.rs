use std::fs;
use std::path::{Path, PathBuf};

// Constants

const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNRELEASED: &str = "Unreleased";
const CRATES: [&str; 3] = ["hoplix-core", "hoplix-app", "hoplix-cli"];
const INSTALLER: &str = "installer/Hoplix.iss";
const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
const RESOURCES: &str = "build/resources.rs";
const DEBIAN_CONTROL: &str = "installer/linux/control";
const RPM_SPEC: &str = "installer/linux/hoplix.spec";
const LINUX_COPYRIGHT: &str = "installer/linux/copyright";
const PORTABLE_MARKER: &str = "installer/hoplix.portable";
const RELEASE_0_2_0: &str =
    "## [0.2.0] - 2026-12-01\n\n### English\n\n- New\n\n### Deutsch\n\n- Neu\n";

// Helpers

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path))
        .unwrap_or_else(|error| panic!("reading {path} failed: {error}"))
        .replace("\r\n", "\n")
}

fn changelog_versions(changelog: &str) -> Vec<String> {
    changelog
        .lines()
        .filter_map(|line| line.strip_prefix("## ["))
        .filter_map(|line| line.split_once(']'))
        .map(|(version, _)| version.to_string())
        .collect()
}

fn changelog_section<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    let heading = format!("\n## [{version}]");
    let start = changelog.find(&heading)? + heading.len();
    let rest = &changelog[start..];
    Some(rest.find("\n## [").map_or(rest, |end| &rest[..end]))
}

fn is_bilingual(section: &str) -> bool {
    section.contains("\n### English\n") && section.contains("\n### Deutsch\n")
}

fn assert_unreleased_is_valid(changelog: &str) {
    let position = changelog_versions(changelog)
        .iter()
        .position(|version| version == UNRELEASED);
    assert!(
        matches!(position, None | Some(0)),
        "[{UNRELEASED}] must be the first section of CHANGELOG.md"
    );
    let section = changelog_section(changelog, UNRELEASED).unwrap_or_default();
    assert!(
        section.trim().is_empty() || is_bilingual(section),
        "the [{UNRELEASED}] entries in CHANGELOG.md need English and Deutsch"
    );
}

fn assert_newest_release_is(changelog: &str, version: &str) {
    let newest = changelog_versions(changelog)
        .into_iter()
        .find(|name| name != UNRELEASED);
    assert!(
        newest.as_deref() == Some(version),
        "the newest version section of CHANGELOG.md must be [{version}], not {newest:?}"
    );
    let section = changelog_section(changelog, version).unwrap_or_default();
    let date = section
        .lines()
        .next()
        .and_then(|heading| heading.strip_prefix(" - "));
    assert!(
        date.is_some_and(is_date),
        "the heading of [{version}] in CHANGELOG.md must be '## [{version}] - YYYY-MM-DD'"
    );
    assert!(
        is_bilingual(section),
        "the [{version}] section of CHANGELOG.md needs English and Deutsch"
    );
}

fn is_date(text: &str) -> bool {
    let number = |part: &str, digits: usize| {
        (part.len() == digits && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    matches!(
        (number(year, 4), number(month, 2), number(day, 2)),
        (Some(_), Some(1..=12), Some(1..=31))
    )
}

fn is_semantic_version(text: &str) -> bool {
    let (core, suffix) = match text.split_once('-') {
        Some((core, suffix)) => (core, Some(suffix)),
        None => (text, None),
    };
    let parts: Vec<_> = core.split('.').collect();
    let core_is_valid = parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    let suffix_is_valid = suffix.is_none_or(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
    });
    core_is_valid && suffix_is_valid
}

fn contains_version_literal(line: &str) -> bool {
    line.split(|c: char| !c.is_ascii_digit() && c != '.')
        .any(|word| word.split('.').filter(|part| !part.is_empty()).count() >= 3)
}

// Tests

#[test]
fn version_is_semantic() {
    assert!(
        is_semantic_version(VERSION),
        "{VERSION} is not a semantic version"
    );
}

#[test]
fn workspace_version_is_the_only_source() {
    let manifest = read("Cargo.toml");
    assert!(
        manifest.contains(&format!("version = \"{VERSION}\"")),
        "Cargo.toml does not declare {VERSION}"
    );
    for name in CRATES {
        let manifest = read(&format!("crates/{name}/Cargo.toml"));
        assert!(
            manifest.contains("version.workspace = true"),
            "{name} has its own version"
        );
    }
}

#[test]
fn lockfile_matches_the_workspace_version() {
    let lockfile = read("Cargo.lock");
    for name in CRATES {
        let entry = format!("name = \"{name}\"\nversion = \"{VERSION}\"");
        assert!(
            lockfile.contains(&entry),
            "Cargo.lock has another version of {name}"
        );
    }
}

#[test]
fn changelog_keeps_unreleased_on_top() {
    assert_unreleased_is_valid(&read("CHANGELOG.md"));
}

#[test]
fn newest_changelog_section_matches_the_version() {
    assert_newest_release_is(&read("CHANGELOG.md"), VERSION);
}

#[test]
fn executables_take_the_package_version() {
    let resources = read(RESOURCES);
    assert!(
        resources.contains("env::var(\"CARGO_PKG_VERSION\")"),
        "{RESOURCES} must read CARGO_PKG_VERSION"
    );
    for key in ["FileVersion", "ProductVersion"] {
        assert!(
            resources.contains(&format!("(\"{key}\", version.as_str())")),
            "{RESOURCES} must use the package version for {key}"
        );
    }
}

#[test]
fn installer_takes_the_version_from_the_release_workflow() {
    let installer = read(INSTALLER);
    assert!(
        installer.contains("#ifndef AppVersion\n  #error"),
        "{INSTALLER} must fail without /DAppVersion"
    );
    assert!(
        installer.contains("AppVersion={#AppVersion}"),
        "{INSTALLER} must use AppVersion"
    );
    for line in installer.lines() {
        assert!(
            !line.trim_start().starts_with("#define AppVersion"),
            "{INSTALLER} defines its own version: {line}"
        );
        assert!(
            line.starts_with("MinVersion=") || !contains_version_literal(line),
            "{INSTALLER} hard-codes a version: {line}"
        );
    }
}

#[test]
fn release_workflow_uses_the_workspace_version() {
    let workflow = read(RELEASE_WORKFLOW);
    for expected in [
        "uses: TripleT3005/TripleT3005/actions/release-version@main",
        "VERSION: ${{ needs.version.outputs.version }}",
        "uses: TripleT3005/TripleT3005/actions/inno-setup@main",
        "script: installer/Hoplix.iss",
        "version: ${{ needs.version.outputs.version }}",
        "defines: AppUrl=${{ env.REPOSITORY_URL }}",
        "target/release/hoplix.exe",
        "uses: TripleT3005/TripleT3005/actions/publish-release@main",
    ] {
        assert!(
            workflow.contains(expected),
            "{RELEASE_WORKFLOW} lacks {expected}"
        );
    }
}

#[test]
fn linux_packages_take_the_workspace_version() {
    for path in [DEBIAN_CONTROL, RPM_SPEC] {
        let text = read(path);
        assert!(
            text.contains(
                "
Version: APP_VERSION
"
            ),
            "{path} must take the version from the release workflow"
        );
        for line in text.lines() {
            assert!(
                !contains_version_literal(line),
                "{path} hard-codes a version: {line}"
            );
        }
    }
    let workflow = read(RELEASE_WORKFLOW);
    for expected in [
        "uses: TripleT3005/TripleT3005/actions/linux-packages@main",
        "version: ${{ env.VERSION }}",
        "control: installer/linux/control",
        "spec: installer/linux/hoplix.spec",
    ] {
        assert!(
            workflow.contains(expected),
            "{RELEASE_WORKFLOW} lacks {expected}"
        );
    }
}

#[test]
fn packages_take_the_repository_address_from_the_manifest() {
    let address = env!("CARGO_PKG_REPOSITORY");
    assert!(!address.is_empty(), "Cargo.toml has no repository");
    let installer = read(INSTALLER);
    assert!(
        installer.contains(
            "#ifndef AppUrl
  #error"
        ),
        "{INSTALLER} must fail without /DAppUrl"
    );
    for path in [INSTALLER, DEBIAN_CONTROL, RPM_SPEC, LINUX_COPYRIGHT] {
        assert!(
            !read(path).contains(address),
            "{path} hard-codes the repository address"
        );
    }
    for path in [DEBIAN_CONTROL, RPM_SPEC, LINUX_COPYRIGHT] {
        assert!(read(path).contains("APP_URL"), "{path} lacks APP_URL");
    }
    let workflow = read(RELEASE_WORKFLOW);
    for expected in [
        "echo \"REPOSITORY_URL=$address\" >> \"$GITHUB_ENV\"",
        r#"sed "s|APP_URL|$REPOSITORY_URL|" installer/linux/copyright"#,
        "replacements: APP_URL=${{ env.REPOSITORY_URL }}",
    ] {
        assert!(
            workflow.contains(expected),
            "{RELEASE_WORKFLOW} lacks {expected}"
        );
    }
}

#[test]
fn only_the_portable_archive_ships_the_portable_marker() {
    assert!(
        root().join(PORTABLE_MARKER).is_file(),
        "{PORTABLE_MARKER} is missing"
    );
    assert!(
        read(RELEASE_WORKFLOW).contains("'installer/hoplix.portable'"),
        "{RELEASE_WORKFLOW} must copy the portable marker into the portable archive"
    );
    assert!(
        !read(INSTALLER).contains("hoplix.portable"),
        "{INSTALLER} must not install the portable marker"
    );
}

#[test]
fn changelog_sections_are_parsed() {
    let text = "# Changelog\n\n## [Unreleased]\n\n## [0.2.0] - 2026-12-01\n\nnew\n\n## [0.1.0] - 2026-11-30\n";
    assert_eq!(changelog_versions(text), ["Unreleased", "0.2.0", "0.1.0"]);
    assert_eq!(
        changelog_section(text, "0.2.0"),
        Some(" - 2026-12-01\n\nnew\n")
    );
    assert_eq!(changelog_section(text, "0.3.0"), None);
}

#[test]
fn unreleased_section_is_validated() {
    assert_unreleased_is_valid("# Changelog\n\n## [Unreleased]\n\n## [0.2.0] - 2026-12-01\n");
    assert_unreleased_is_valid("# Changelog\n\n## [0.2.0] - 2026-12-01\n\nnew\n");
    assert_unreleased_is_valid(
        "# Changelog\n\n## [Unreleased]\n\n### English\n\n- New\n\n### Deutsch\n\n- Neu\n\n## [0.2.0] - 2026-12-01\n",
    );
}

#[test]
#[should_panic(expected = "must be the first section")]
fn unreleased_below_a_version_is_rejected() {
    assert_unreleased_is_valid("# Changelog\n\n## [0.2.0] - 2026-12-01\n\n## [Unreleased]\n");
}

#[test]
#[should_panic(expected = "need English and Deutsch")]
fn unreleased_entries_in_one_language_are_rejected() {
    assert_unreleased_is_valid(
        "# Changelog\n\n## [Unreleased]\n\n### English\n\n- New\n\n## [0.2.0] - 2026-12-01\n",
    );
}

#[test]
fn newest_release_section_is_validated() {
    assert_newest_release_is(
        &format!("# Changelog\n\n## [Unreleased]\n\n{RELEASE_0_2_0}\n## [0.1.0] - 2026-11-30\n"),
        "0.2.0",
    );
    assert_newest_release_is(&format!("# Changelog\n\n{RELEASE_0_2_0}"), "0.2.0");
}

#[test]
#[should_panic(expected = "must be [0.2.1], not Some(\"0.2.0\")")]
fn version_without_changelog_section_is_rejected() {
    assert_newest_release_is(
        &format!("# Changelog\n\n## [Unreleased]\n\n{RELEASE_0_2_0}"),
        "0.2.1",
    );
}

#[test]
#[should_panic(expected = "must be [0.2.0], not None")]
fn changelog_without_version_sections_is_rejected() {
    assert_newest_release_is("# Changelog\n\n## [Unreleased]\n", "0.2.0");
}

#[test]
#[should_panic(expected = "must be '## [0.2.0] - YYYY-MM-DD'")]
fn version_heading_without_date_is_rejected() {
    assert_newest_release_is(
        &format!(
            "# Changelog\n\n{}",
            RELEASE_0_2_0.replace(" - 2026-12-01", "")
        ),
        "0.2.0",
    );
}

#[test]
#[should_panic(expected = "[0.2.0] section of CHANGELOG.md needs English and Deutsch")]
fn version_section_in_one_language_is_rejected() {
    assert_newest_release_is(
        "# Changelog\n\n## [0.2.0] - 2026-12-01\n\n### English\n\n- New\n",
        "0.2.0",
    );
}

#[test]
fn version_helpers_detect_versions() {
    assert!(is_semantic_version("1.2.3"));
    assert!(is_semantic_version("0.3.0-beta.1"));
    assert!(!is_semantic_version("1.2"));
    assert!(!is_semantic_version("1.2.3-"));
    assert!(contains_version_literal("AppVersion=0.2.0"));
    assert!(!contains_version_literal("AppVersion={#AppVersion}"));
    assert!(is_date("2026-12-07"));
    assert!(!is_date("2026-13-01"));
    assert!(!is_date("2026-12-7"));
    assert!(!is_date("07.12.2026"));
    assert!(!is_date("2026-12-07 (beta)"));
}
