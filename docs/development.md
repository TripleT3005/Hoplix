# Developing Hoplix

[← Back to the README](../README.md#english) · This page is available in English only.

## Building

Requires Rust 1.89 or newer.
On Debian or Ubuntu, install `pkg-config`, `libxkbcommon-dev` and `libwayland-dev` first.

```sh
cargo build --release
```

The program is `target/release/hoplix` (`hoplix.exe` on Windows); keep the `lang` folder next to it. The command-line tool is `target/release/hoplix-cli`.

## Tests

Tests: `cargo test`. The SFTP integration tests are skipped by default; run them against a test server with `cargo test -p hoplix-core --test sftp -- --ignored` after setting `HOPLIX_TEST_SFTP_HOST`, `HOPLIX_TEST_SFTP_USER` and `HOPLIX_TEST_SFTP_KEY` or `HOPLIX_TEST_SFTP_PASSWORD` (optional: `HOPLIX_TEST_SFTP_PORT`, `HOPLIX_TEST_SFTP_PASSPHRASE`, `HOPLIX_TEST_SFTP_OTHER_KEY`). The keyring tests write to the real system keyring and are skipped too: `cargo test -p hoplix-core --lib -- --ignored`. `--test scp` runs the SCP tests with the same variables. `--test keyboard_interactive` needs an sshd with keyboard-interactive and a TOTP module: `HOPLIX_TEST_KI_HOST`, `HOPLIX_TEST_KI_USER`, `HOPLIX_TEST_KI_KEY`, `HOPLIX_TEST_KI_PASSWORD`, `HOPLIX_TEST_KI_TOTP` (base32 secret), `HOPLIX_TEST_KI_KEY_PORT` (publickey then keyboard-interactive) and `HOPLIX_TEST_KI_PASSWORD_PORT` (password and code by keyboard-interactive). The FTP tests work the same way with `--test ftp` and `HOPLIX_TEST_FTP_HOST`, `HOPLIX_TEST_FTP_USER`, `HOPLIX_TEST_FTP_PASSWORD` (optional: `HOPLIX_TEST_FTP_PORT`, `HOPLIX_TEST_FTP_PROTOCOL` = `ftp`, `ftpes` or `ftps`). `--test webdav` (Apache and Nextcloud) and `--test s3` (moto and Garage) need the variables of the test servers below.

## Test servers and screenshots

[tests/servers](../tests/servers/README.md) has a Docker Compose project with all these servers (and WebDAV, Nextcloud, S3 and a Linux desktop for manual tests) and the helper `scripts/test-servers.ps1`, which generates local credentials and sets the variables. `scripts/screenshots.ps1` (Windows PowerShell and Python 3) creates the screenshots in the README from demo data and the test container.

## Languages

The CI checks the language files with the shared [`languages` action](https://github.com/TripleT3005/TripleT3005/tree/main/actions#languages) from [TripleT3005/TripleT3005](https://github.com/TripleT3005/TripleT3005): headers, codes, keys, placeholders and escapes. The tables in [LANGUAGES.md](../LANGUAGES.md) are generated from the file headers, and the CI fails if they are out of date. To update them, run [`languages.py`](https://github.com/TripleT3005/TripleT3005/blob/main/scripts/languages.py) (Python 3, standard library only): `python languages.py --name-column "Name in the language list" --repository https://github.com/TripleT3005/Hoplix --strict-escapes --write`.

## Third-party licenses

The license list for releases is created with [`third_party_licenses.py`](https://github.com/TripleT3005/TripleT3005/blob/main/scripts/third_party_licenses.py), which needs Python 3 (standard library only): `python third_party_licenses.py --title Hoplix --rust-std --platform x86_64-pc-windows-msvc --platform x86_64-unknown-linux-gnu --notice-file ring=LICENSE --notice-file ring=src/polyfill/once_cell/LICENSE-MIT --output THIRD-PARTY-LICENSES.txt`. The installer and the packages need this file. The script and its tests are shared by several projects and maintained in [TripleT3005/TripleT3005](https://github.com/TripleT3005/TripleT3005); the workflows use it through the shared actions there.

## Releases

The version and the repository address are set once in the workspace `Cargo.toml`. When a new version reaches `main`, the release workflow builds Hoplix for Windows x64 and Linux x64 and publishes it as `v<version>`: the portable ZIP (with `installer/hoplix.portable`), the installer (Inno Setup, `installer/Hoplix.iss`, which gets the version and the repository address from the workflow), the Linux archive and the `.deb` and `.rpm` packages (from `installer/linux`: desktop file, `control` and `hoplix.spec` with the version and the repository address filled in by the workflow, `copyright`; the C library dependencies of the `.deb` come from `dpkg-shlibdeps`, those of the `.rpm` from `rpmbuild`, the windowing libraries that Hoplix loads at run time are listed by hand), each with a `.sha256` file and a build provenance attestation, verifiable with `gh attestation verify FILE --repo TripleT3005/Hoplix`. The workflow installs the `.deb` on the runner and checks the versions, the desktop file and the libraries. The section of the version in [CHANGELOG.md](../CHANGELOG.md), with English and German notes, becomes the release notes; the release fails without it and while `[Unreleased]` still has entries. Versions `0.x` and versions with a suffix like `1.0.0-beta.1` are pre-releases. With the repository secret `VT_API_KEY`, all files are uploaded to VirusTotal and the scan links are added to the release notes; without it the workflow only warns. After a successful release, the repository secret `DISCORD_WEBHOOK` announces it on Discord; without it the workflow only warns. Pull requests that change the release workflow or the installer build and package everything and prepare the release notes as a dry run without publishing. Reading the version, the changelog checks, the license list, the `.deb` and `.rpm` packages with their glibc check, the installer and publishing use the shared actions from [TripleT3005/TripleT3005](https://github.com/TripleT3005/TripleT3005/tree/main/actions).

## Dependency updates

Dependabot updates of components built into Hoplix are not entered in the changelog one by one, but collected in the section of the next version, in English and German, e.g. `Updated third-party components: tokio 1.54.1.` [`dependency_updates.py`](https://github.com/TripleT3005/TripleT3005/blob/main/scripts/dependency_updates.py) (next to `third_party_licenses.py`): `python dependency_updates.py --platform x86_64-pc-windows-msvc --platform x86_64-unknown-linux-gnu` lists them since the last release and suggests the entry. The release workflow fails if one of them is missing from the section of the new version.
