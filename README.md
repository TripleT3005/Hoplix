# <img src="assets/icons/icon.svg" alt="" width="40" height="40" align="center"> Hoplix

<!-- web:skip -->
[English](#english) · [Deutsch](#deutsch)
<!-- /web:skip -->

## English

Hoplix is a file transfer client for Windows and Linux, written in Rust with [iced](https://iced.rs). It connects to SFTP, SCP, FTP, FTPS and WebDAV servers and to Amazon S3 or S3-compatible storage, transfers files and whole folders, compares and synchronises folders and opens files in external programs. A command-line tool, `hoplix-cli`, uses the same core.

> **Work in progress:** Hoplix is at an early stage of development. Features, settings files and the user interface may still change.

> Feedback and bug reports are welcome as [issues](../../issues). Not affiliated with or endorsed by Microsoft, the GNOME project, KDE, Nextcloud or ownCloud. Windows is a trademark of the Microsoft group of companies.

<p>
  <img src="assets/screenshot-light.png" alt="Hoplix in light mode with tabs for a local demo folder and two demo servers and the transfers panel with a running download" width="49%">
  <img src="assets/screenshot-dark.png" alt="Hoplix in dark mode with tabs for a local demo folder and two demo servers and the transfers panel with a running download" width="49%">
</p>

### Features
- SFTP, SCP, FTP, FTPS (explicit and implicit TLS), WebDAV and S3 (Amazon S3 and compatible), with SSH agent, one-time codes and other SSH sign-in questions, jump host and SOCKS5 or HTTP proxy
- Site manager with folders, export and import; passwords in the system keyring or a file encrypted with a master password
- Transfer queue with resume, parallel and speed limits, a history and optional checksum checks
- Compare and synchronise folders, locally and on servers
- Keep a server folder up to date: watch a local folder and upload changes automatically
- Edit files from servers in an external editor and upload the saved changes
- Preview of text files next to the file list
- Modern layout with tabs or classic layout with two panes
- Light and dark mode, English and German
- `hoplix-cli` for scripts, with the same core and the saved sites
- No telemetry; the only network access apart from your servers is an optional update check (see [Privacy](#privacy))

The classic layout shows a local folder and a server side by side:

<p>
  <img src="assets/classic-light.png" alt="Hoplix in the classic layout in light mode with a local demo folder on the left and a demo server on the right" width="49%">
  <img src="assets/classic-dark.png" alt="Hoplix in the classic layout in dark mode with a local demo folder on the left and a demo server on the right" width="49%">
</p>

### Installation

Download one of the files from [Releases](../../releases):

- **Installer** `Hoplix-<version>-windows-x64-setup.exe` – installs Hoplix and `hoplix-cli` for the current user (default, no administrator rights, to `%LOCALAPPDATA%\Programs\Hoplix`) or for all users (to `C:\Program Files\Hoplix`, asks for administrator rights) and adds a Start menu entry and optionally a desktop shortcut. It can be removed under Settings → Apps.
- **Portable for Windows** `Hoplix-<version>-windows-x64-portable.zip` – extract it to any folder, for example on a USB stick, and start `hoplix.exe`. Keep the `lang` folder next to the program. The ZIP contains the file `hoplix.portable`: while it is next to the program, Hoplix keeps everything in the `config` folder beside it (see *Portable mode* below).
- **Debian, Ubuntu and derivatives** `hoplix_<version>_amd64.deb` – install it with `sudo apt install ./hoplix_<version>_amd64.deb`. It installs `hoplix` and `hoplix-cli` to `/usr/bin`, the language files to `/usr/share/hoplix/lang` and a menu entry with icon. Remove it with `sudo apt remove hoplix`.
- **Fedora, openSUSE and other RPM-based systems** `hoplix-<version>-1.x86_64.rpm` – install it with `sudo dnf install ./hoplix-<version>-1.x86_64.rpm` (or `sudo zypper install …`), remove it with `sudo dnf remove hoplix`.
- **Portable for Linux** `Hoplix-<version>-linux-x64.tar.gz` – extract it and start `hoplix`. Keep the `lang` folder next to the program.

The Linux programs need the C library (glibc 2.35 or newer, as in Ubuntu 22.04, Debian 12 and Fedora 36) and, for the window, the libraries for X11 and Wayland (`libxkbcommon`, `libwayland-client`, `libX11`, `libX11-xcb`, `libXcursor`, `libXi`, `libxkbcommon-x11`); the packages pull them in. EGL (`libegl1`, `libwayland-egl1`) is recommended for drawing with the graphics card; without it, Hoplix draws in software.

**Portable mode:** if a file named `hoplix.portable` is next to `hoplix.exe` or `hoplix` (and `hoplix-cli`), all configuration files – settings, sites, open tabs, trusted keys and certificates, the encrypted password file, recent connections, bookmarks, unfinished transfers and the history – are kept in the folder `config` next to the programs instead of your user profile. Delete the file to go back to the user profile; an existing `HOPLIX_CONFIG_DIR` environment variable still wins. In portable mode, new installations keep saved passwords in the file encrypted with a master password, because entries in the Windows Credential Manager or the system keyring would stay on the computer; you can still choose the keyring in *Settings → Saved passwords*. Files opened for editing are still copied to the temporary folder of the computer. The installer and the Linux packages do not include the file.

Versions 0.x are published as pre-releases. The programs are not signed, so SmartScreen may warn on the first start: "More info" → "Run anyway". Each file has a `.sha256` file to verify the download, and the release notes link a VirusTotal scan. Changes are listed in the [changelog](CHANGELOG.md).

#### Installer parameters

The installer accepts the usual Inno Setup parameters, e.g. for a silent installation:

| Parameter | Effect |
|---|---|
| `/CURRENTUSER` | Install for the current user only (default) |
| `/ALLUSERS` | Install for all users (asks for administrator rights) |
| `/DIR="C:\Path"` | Installation folder |
| `/SILENT`, `/VERYSILENT` | Without wizard (with or without progress window) |
| `/SUPPRESSMSGBOXES` | No message boxes in silent mode |
| `/TASKS="desktopicon"` | Add a desktop shortcut; without the parameter there is none |
| `/NOICONS` | No Start menu entry |
| `/LOG="C:\Path\setup.log"` | Write a log file |

Example: `Hoplix-0.2.0-windows-x64-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /ALLUSERS /TASKS="desktopicon"`

Settings such as the language, the layout or the editor are stored per user and are not set by the installer. Uninstalling removes the program and its shortcuts but keeps your settings, sites and trusted server keys in `%APPDATA%\Hoplix` and the passwords saved in the Windows Credential Manager.

### Usage

- Every local folder and every server opens in its own tab (modern layout), or local folder and server sit side by side in two panes (classic layout). Drag files onto another tab or pane, or use **Copy to…**, to upload, download or copy from one server to another.
- **Connect** opens a connection over SFTP, SCP, FTP, FTPS, WebDAV or S3 in a new tab; **Sites** keeps your servers in groups with their sign-in, jump host, proxy and advanced settings.
- The **Transfers** panel at the bottom shows the queue with progress, pause, resume and retry, the history and the checksum results.
- **Compare** (Ctrl+D) marks the differences between two folders, **Synchronise…** (Ctrl+Shift+D) copies between them, and **Keep server folder up to date…** uploads local changes by itself.
- **Edit** (F4) opens a file in your editor and, for files from a server, offers to upload the saved changes; **Preview** (F3) shows text files next to the list.
- **Commands** (Ctrl+K) opens the command palette, a right-click the context menu; *Settings* holds appearance, language, layout, transfer and connection options.

<p><img src="assets/sites-light.png" alt="The site manager with the groups Customers, Project, Private and Work and demo sites for SFTP, SCP, FTPS, WebDAV and S3" width="70%"></p>

The [full usage guide](https://github.com/TripleT3005/Hoplix/blob/main/docs/usage.md) describes every function and setting.

#### Keyboard shortcuts

Shortcuts work in the file list, not while you type in a text field.

| Keys | Action |
| --- | --- |
| Ctrl+K | Command palette |
| Enter | Open the selected folder or file |
| F4 | Edit the selected file in the external editor |
| F3 | Show or hide the preview |
| Backspace, Alt+↑ | Parent folder |
| F5 | Refresh |
| F2 | Rename |
| Del | Delete (asks first) |
| ↑, ↓, Page ↑, Page ↓, Home, End | Move the selection; with Shift, extend it |
| Ctrl+A | Select all |
| Ctrl+F | Filter the list (Esc clears the filter) |
| Ctrl+Shift+F | Search in subfolders |
| Alt+←, Alt+→, mouse back and forward buttons | Back, forward |
| Ctrl+B | Bookmark the current folder |
| Ctrl+Shift+C | Copy the paths of the selection |
| Menu key, Shift+F10 | Context menu of the selection |
| Alt+Enter | Properties and permissions |
| Ctrl+D | Compare the folders, or stop comparing |
| Ctrl+Shift+D | Synchronise the folders |
| Ctrl+T, Ctrl+W | New tab, close tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next, previous tab |
| Esc | Close a dialog, the palette or a page; clear the filter |

Ctrl+F and Ctrl+Shift+F also work while a text field has the focus. While the filter field has the focus, the arrow keys and Enter still move through and open the list.

These are the defaults: **Settings → Keyboard shortcuts** changes, removes or adds shortcuts (up to two per action, also for actions without one, such as *Settings* or *Keep server folder up to date…*).

#### Command line

`hoplix-cli` offers the same operations without a window:

```sh
hoplix-cli ls sftp://user@example.com/var/www --key ~/.ssh/id_ed25519
hoplix-cli sync -r website sftp://user@example.com/var/www --key id_ed25519 --delete --exclude "*.tmp" --dry-run
```

All commands, targets and options are described in [docs/cli.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/cli.md).

### How it works

- `crates/hoplix-core` defines a common file system interface with a local, an SFTP, an SCP, an FTP/FTPS, a WebDAV and an S3 backend, all in pure Rust; `crates/hoplix-app` contains the iced user interface, `crates/hoplix-cli` the command-line tool.
- HTTP for WebDAV, S3 and the update check, the XML and JSON readers, the SOCKS5 and HTTP CONNECT proxies and the AWS signature are small in-house implementations, without an HTTP, XML or AWS crate; TLS uses `rustls` with the system certificate store.
- The transfer queue streams every file from the source to the target in 128 KiB blocks, so copies between two servers never touch the local disk; it handles parallel and speed limits, retries, resuming and checksums.
- Comparing and synchronising match both folders by name and compare size and modification time; a sync builds a plan first. Keeping a server folder up to date reads the local folder at each check, without file system notifications. Every target path is checked so that nothing is written outside the chosen folder.
- Sites are stored without passwords; saved passwords go to the system keyring or to `secrets.vault`, encrypted with AES-256-GCM and a key derived from the master password with PBKDF2-HMAC-SHA256.

Details on every protocol, the queue, the stored files and the build: [docs/how-it-works.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/how-it-works.md).

### Privacy

Hoplix connects to the servers you enter yourself and, for the update check, to GitHub; there is no telemetry.

- **Update check (app only, not `hoplix-cli`):** Hoplix sends an HTTPS GET request to `api.github.com` for `/repos/TripleT3005/Hoplix/releases?per_page=10`, the list of the latest Hoplix releases. If GitHub answers with a redirect, Hoplix follows it at most three times and only to `github.com` or its subdomains. This happens once a day a few seconds after start-up while *Check for updates automatically* is on, and whenever you click *Check now*; with the automatic check off, Hoplix contacts GitHub only on *Check now*. The request carries only the headers `Host`, `User-Agent: Hoplix/<version>` (the installed version) and `Connection: close`: no cookies, no identifier, no information about your system, your settings or your servers. As with any connection, GitHub sees your IP address. Hoplix receives the release list (version, release page address, draft and pre-release flags; everything else is ignored), reads at most 1 MiB and gives up after 15 seconds. Hoplix stores the time of the last check, the newest known version with its release page and the version it last told you about in `settings.conf`. *Open release page* and the status bar link open the release page on `github.com` in your default browser; Hoplix itself downloads nothing.

- **SFTP:** Hoplix opens an SSH connection to the server and port you entered. It sends your user name and either your password or a signature made with your private key; the key itself never leaves your computer. Everything else (folder listings, files you download or upload, renames, deletions) goes through this encrypted connection only.
- **SCP:** same SSH connection as SFTP. Instead of the SFTP subsystem, Hoplix runs commands over it: `scp -f`/`scp -t` for downloads and uploads, `ls -lanb --time-style=+%s` to list folders and read details, `pwd` for the home folder, `mkdir`, `rmdir`, `rm`, `mv`, `chmod` and `touch` for the matching actions, and for checksums once a check which of `sha256sum`, `sha1sum` and `md5sum` exist and then that program with the file path. Every path is passed in single quotes, so names are never interpreted by the shell. The commands, paths and file contents go only through the encrypted SSH connection.
- **Sign-in questions:** the answers you type in the sign-in dialog (or on the terminal with `hoplix-cli`) go only to the server or jump host that asked, through its encrypted SSH connection, and are not stored. The saved password is sent as an answer only to a question that is exactly `Password:` (or `user@host's password:`), at most once per sign-in attempt and never again after the server rejected it.
- **WebDAV over HTTPS:** Hoplix opens TLS connections to the server and port you entered and sends one HTTP request per action (`PROPFIND`, `GET`, `PUT`, `MKCOL`, `DELETE`, `MOVE`, on Nextcloud and ownCloud also `PROPPATCH`) for the paths you work with. Each request carries `Host`, `User-Agent: Hoplix/<version>`, once the server has asked for a sign-in an `Authorization` header, and the headers the action needs (`Depth`, `Content-Type`, `Range`, `Destination`, `Overwrite`, `Transfer-Encoding`, `Expect`, `Accept-Encoding`). With Digest only a hash of your password is sent, with Basic the user name and password are sent base64-encoded, both inside the encrypted connection. Cookies are neither stored nor sent. The certificate is checked like for FTPS.
- **WebDAV over HTTP:** the same requests, but **unencrypted**: folder listings and file contents can be read on the way, and with Basic sign-in also your password (with Digest only a hash of it).
- **FTPS:** like FTP below, but the control connection and all data connections are encrypted with TLS. To check the certificate, the system may look up revocation information as it does for other programs.
- **S3:** Hoplix sends HTTPS requests (HTTP only with *Unencrypted HTTP* or an `http://` endpoint) to the endpoint you entered or to `s3.<region>.amazonaws.com`. Every request is signed with AWS Signature Version 4 and carries your access key ID, the date, the region and a signature computed from your secret access key; the secret itself is never sent. A session token is sent in the header `x-amz-security-token`. The requests name the bucket and the object keys (paths) you list, read, upload, rename or delete, carry the file contents and the header `User-Agent: Hoplix/<version>`. Over HTTP, file contents, object keys and the access key ID can be read on the way, and a captured request could be replayed for up to 15 minutes. The secret access key is stored like a password, only with *Save secret access key*; `sites.conf`, `recent.conf` and `queue.conf` keep endpoint, port, bucket, region, the addressing style, the HTTP choice and the access key ID, never the secret or a session token.
- **FTP:** the user name, the password, folder listings and file contents are sent **unencrypted** and can be read by anyone on the way. Anonymous sign-in (`ftp://` without a user in `hoplix-cli`) sends `anonymous@` as password.
- **Active FTP and keep-alive:** in active FTP mode, Hoplix opens a listening port on your computer for each transfer and tells the server its local address and port; only the server may connect to it. The keep-alive sends an SSH keep-alive or `NOOP` to the server you are connected to, nothing else.
- **Checksums:** with *Verify after transfer* on (or `--verify`), Hoplix asks the server for the checksum of each copied file: on FTP and FTPS with `OPTS HASH` and `HASH`, `XSHA256`, `XSHA1`, `XMD5` or `XCRC` and the file path, on SFTP once a second SFTP channel to read the offered extensions and then `check-file-name` or `md5-hash` with the file path. Only the checksum comes back; no file content is sent for it and, except on SCP (see above), no remote command is run. WebDAV offers no checksums, so only the size is compared. Files on your computer are hashed locally.
- **Proxy:** with a proxy, Hoplix connects only to the proxy, and the proxy connects to the server. The proxy sees your IP address, the host name and port of the server, when and how long you are connected and how much data flows. Its user name and password go to the proxy unencrypted (SOCKS5 as plain text, HTTP CONNECT base64-encoded in the `Proxy-Authorization` header, which is just as readable). SFTP, FTPS and WebDAV over HTTPS stay encrypted through the proxy; with plain FTP or WebDAV over HTTP the proxy can read everything, including your password (for WebDAV with Digest sign-in only a hash of it).
- **Jump host:** the jump host gets your user name and password or key signature for it, and sees the host name and port of the target, when you are connected and how much data flows. The session with the target is encrypted from Hoplix to the target, so the jump host cannot read your files or your sign-in at the target.
- **SSH agent:** with the sign-in *SSH agent* or `--agent`, Hoplix asks the agent on your computer for its public keys and lets it sign the sign-in; nothing else is read from the agent. The server sees the public key of every key Hoplix tries until one is accepted.
- **SSH keys:** generating a key happens only on your computer, without any network access. The private key file is created with permissions 600 on Linux; on Windows it inherits the permissions of its folder, which in `%USERPROFILE%\.ssh` means only you, SYSTEM and the administrators can read it. *Put public key on server…* and `copy-id` connect only when you ask, to the server of the site with its sign-in, read `~/.ssh/authorized_keys` there and append the public key line; the private key and the passphrase are never sent. The password typed for this is used once and not saved.
- **Saved data:** the settings file, `session.conf` with the folders of your open tabs and the window position, the `known_hosts` file with the keys of servers you chose to always trust, the `trusted_certificates` file with certificate fingerprints you chose to always trust, and `sites.conf` with your sites, including jump host and proxy (no passwords). `bookmarks.conf` and the bookmarks in `sites.conf` keep the names and paths of the folders you bookmarked. `recent.conf` keeps the last 10 connections without a saved site (protocol, server, port, user name, sign-in method, key file path and WebDAV base path, and the address, port, user name and sign-in method of a jump host or proxy, never a password or passphrase) while *Remember recent connections* is on. `queue.conf` holds the unfinished transfers while *Restore unfinished transfers* is on: local paths, site ids or, for connections without a site, the same connection details as `recent.conf`, the folders and files being copied and how far they got, never a password or passphrase. `history.conf` holds up to the chosen number of finished transfers while *Keep a transfer history* is on: time, direction, source and target as `user@server:path` or a local path (no passwords, URLs without credentials), size, duration, result with the error message and the checksum result. Exports of the history go only to the file you name. Passwords and passphrases are stored only when you tick *Save password*, and only in the Windows Credential Manager, the Linux system keyring or the encrypted `secrets.vault`, never as plain text. In portable mode all these files are in the `config` folder next to the program, so anyone with the folder (for example the USB stick) has them; the passwords stay protected by the master password. Nothing of this is sent anywhere.
- **Exported site lists** are written only where you choose. A file without passwords is plain text: anyone who gets it can read your server addresses, ports, user names, key file paths, folders and notes, but no passwords. A file with passwords is encrypted with the password you chose; keep that password safe, Hoplix cannot recover it.
- **Search, folder size and permissions** only list folders and read or change permissions on the server or computer of the tab, through the connection that is already open; no other connection is made.
- **Preview:** files on a server are only read while the preview is open and after the selection has rested, at most 256 KiB per file, through the connection that is already open, and only into memory; Hoplix writes nothing of it to disk and forgets it when the selection changes. Local files are read the same way. Dropped files are uploaded or copied only into the folder you drop them on. *Copy path* puts the paths on the clipboard of your system, where other programs can read them.
- Locally, Hoplix reads only the folders you open or search. Files you open or edit from a server are copied to a folder `hoplix-edit-…` in the temporary folder of your user account and deleted when Hoplix closes; folders left behind by a crash are deleted the next time Hoplix starts, once the process that created them no longer runs; opening a file starts the default program or the editor you set, nothing else.

<!-- web:skip -->

### Building

Requires Rust 1.89 or newer.
On Debian or Ubuntu, install `pkg-config`, `libxkbcommon-dev` and `libwayland-dev` first.

```sh
cargo build --release
```

The program is `target/release/hoplix` (`hoplix.exe` on Windows); keep the `lang` folder next to it. The command-line tool is `target/release/hoplix-cli`.

Tests: `cargo test`. Integration tests against test servers, the helper scripts, the language list, the license list and the release process are described in [docs/development.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/development.md).

<!-- /web:skip -->

### License

Copyright © TripleT3005. Hoplix is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. Hoplix is distributed in the hope that it will be useful, but without any warranty; see the license for details.

Versions up to and including 0.6.2 were released under the MIT license and stay available under it.

The name Hoplix and its logo are not part of the license: modified versions, and copies that are sold, must not use them.

Release packages, the installer and the Linux packages include `THIRD-PARTY-LICENSES.txt` with the licenses of all third-party components built into Hoplix. The CI fails if a dependency uses a license that is not on the allow list in [`scripts/third_party_licenses.py`](scripts/third_party_licenses.py).

## Deutsch

Hoplix ist ein Client zur Dateiübertragung für Windows und Linux, geschrieben in Rust mit [iced](https://iced.rs). Er verbindet sich mit SFTP-, SCP-, FTP-, FTPS- und WebDAV-Servern sowie mit Amazon S3 oder S3-kompatiblem Speicher, überträgt Dateien und ganze Ordner, vergleicht und synchronisiert Ordner und öffnet Dateien in externen Programmen. Das Kommandozeilenwerkzeug `hoplix-cli` nutzt denselben Kern.

> **Work in progress:** Hoplix steht noch am Anfang der Entwicklung. Funktionen, Einstellungsdateien und Oberfläche können sich noch ändern.

> Rückmeldungen und Fehlerberichte gern als [Issue](../../issues). Keine Verbindung zu Microsoft, dem GNOME-Projekt, KDE, Nextcloud oder ownCloud und nicht von ihnen unterstützt. Windows ist eine Marke der Microsoft-Unternehmensgruppe.

<p>
  <img src="assets/screenshot-light-de.png" alt="Hoplix im hellen Modus mit Tabs für einen lokalen Beispielordner und zwei Beispielserver und dem Übertragungsbereich mit einem laufenden Download" width="49%">
  <img src="assets/screenshot-dark-de.png" alt="Hoplix im dunklen Modus mit Tabs für einen lokalen Beispielordner und zwei Beispielserver und dem Übertragungsbereich mit einem laufenden Download" width="49%">
</p>

### Funktionen
- SFTP, SCP, FTP, FTPS (explizites und implizites TLS), WebDAV und S3 (Amazon S3 und kompatible), mit SSH-Agent, Einmalcodes und anderen SSH-Anmeldefragen, Jump-Host und SOCKS5- oder HTTP-Proxy
- Serververwaltung mit Ordnern, Export und Import; Passwörter im Schlüsselbund des Systems oder in einer mit einem Master-Passwort verschlüsselten Datei
- Übertragungswarteschlange mit Fortsetzen, Parallel- und Tempolimits, Verlauf und optionaler Prüfsummenprüfung
- Ordner vergleichen und synchronisieren, lokal und auf Servern
- Server-Ordner aktuell halten: einen lokalen Ordner beobachten und Änderungen automatisch hochladen
- Dateien von Servern in einem externen Editor bearbeiten und die gespeicherten Änderungen hochladen
- Vorschau von Textdateien neben der Dateiliste
- Moderne Ansicht mit Tabs oder klassische Ansicht mit zwei Bereichen
- Heller und dunkler Modus, Englisch und Deutsch
- `hoplix-cli` für Skripte, mit demselben Kern und den gespeicherten Servern
- Keine Telemetrie; einziger Netzwerkzugriff außer zu deinen Servern ist eine abschaltbare Update-Prüfung (siehe [Datenschutz](#datenschutz))

Die klassische Ansicht zeigt einen lokalen Ordner und einen Server nebeneinander:

<p>
  <img src="assets/classic-light-de.png" alt="Hoplix in der klassischen Ansicht im hellen Modus mit einem lokalen Beispielordner links und einem Beispielserver rechts" width="49%">
  <img src="assets/classic-dark-de.png" alt="Hoplix in der klassischen Ansicht im dunklen Modus mit einem lokalen Beispielordner links und einem Beispielserver rechts" width="49%">
</p>

### Installation

Eine der Dateien unter [Releases](../../releases) herunterladen:

- **Installer** `Hoplix-<Version>-windows-x64-setup.exe` – installiert Hoplix und `hoplix-cli` für den aktuellen Benutzer (Standard, ohne Administratorrechte, nach `%LOCALAPPDATA%\Programs\Hoplix`) oder für alle Benutzer (nach `C:\Program Files\Hoplix`, fragt nach Administratorrechten) und legt einen Startmenü-Eintrag und auf Wunsch eine Desktop-Verknüpfung an. Entfernen lässt es sich unter Einstellungen → Apps.
- **Portabel für Windows** `Hoplix-<Version>-windows-x64-portable.zip` – in einen beliebigen Ordner entpacken, zum Beispiel auf einem USB-Stick, und `hoplix.exe` starten. Den Ordner `lang` neben dem Programm lassen. Die ZIP enthält die Datei `hoplix.portable`: Solange sie neben dem Programm liegt, speichert Hoplix alles im Ordner `config` daneben (siehe *Portabler Modus* unten).
- **Debian, Ubuntu und Ableger** `hoplix_<Version>_amd64.deb` – mit `sudo apt install ./hoplix_<Version>_amd64.deb` installieren. Das Paket legt `hoplix` und `hoplix-cli` nach `/usr/bin`, die Sprachdateien nach `/usr/share/hoplix/lang` und einen Menüeintrag mit Icon an. Entfernen mit `sudo apt remove hoplix`.
- **Fedora, openSUSE und andere RPM-basierte Systeme** `hoplix-<Version>-1.x86_64.rpm` – mit `sudo dnf install ./hoplix-<Version>-1.x86_64.rpm` (bzw. `sudo zypper install …`) installieren, mit `sudo dnf remove hoplix` entfernen.
- **Portabel für Linux** `Hoplix-<Version>-linux-x64.tar.gz` – entpacken und `hoplix` starten. Den Ordner `lang` neben dem Programm lassen.

Die Linux-Programme brauchen die C-Bibliothek (glibc 2.35 oder neuer, wie in Ubuntu 22.04, Debian 12 und Fedora 36) und für das Fenster die Bibliotheken für X11 und Wayland (`libxkbcommon`, `libwayland-client`, `libX11`, `libX11-xcb`, `libXcursor`, `libXi`, `libxkbcommon-x11`); die Pakete ziehen sie mit. EGL (`libegl1`, `libwayland-egl1`) wird empfohlen, damit die Grafikkarte zeichnet; ohne zeichnet Hoplix in Software.

**Portabler Modus:** Liegt eine Datei namens `hoplix.portable` neben `hoplix.exe` bzw. `hoplix` (und `hoplix-cli`), stehen alle Konfigurationsdateien – Einstellungen, Server, offene Tabs, vertrauenswürdige Schlüssel und Zertifikate, die verschlüsselte Passwortdatei, letzte Verbindungen, Lesezeichen, unfertige Übertragungen und der Verlauf – im Ordner `config` neben den Programmen statt in deinem Benutzerprofil. Löschst du die Datei, nutzt Hoplix wieder das Benutzerprofil; eine gesetzte Umgebungsvariable `HOPLIX_CONFIG_DIR` hat weiterhin Vorrang. Im portablen Modus speichern neue Installationen Passwörter in der mit einem Master-Passwort verschlüsselten Datei, weil Einträge in der Windows-Anmeldeinformationsverwaltung oder im Schlüsselbund auf dem Computer blieben; unter *Einstellungen → Gespeicherte Passwörter* lässt sich trotzdem der Schlüsselbund wählen. Zum Bearbeiten geöffnete Dateien landen weiterhin im temporären Ordner des Computers. Installer und Linux-Pakete enthalten die Datei nicht.

Versionen 0.x erscheinen als Vorabversionen. Die Programme sind nicht signiert, daher kann SmartScreen beim ersten Start warnen: „Weitere Informationen“ → „Trotzdem ausführen“. Zu jeder Datei gibt es eine `.sha256`-Datei zum Prüfen des Downloads, und die Release-Notizen verlinken einen VirusTotal-Scan. Änderungen stehen im [Changelog](CHANGELOG.md).

#### Installer-Parameter

Der Installer kennt die üblichen Inno-Setup-Parameter, z. B. für eine stille Installation:

| Parameter | Wirkung |
|---|---|
| `/CURRENTUSER` | Nur für den aktuellen Benutzer installieren (Standard) |
| `/ALLUSERS` | Für alle Benutzer installieren (fragt nach Administratorrechten) |
| `/DIR="C:\Pfad"` | Installationsordner |
| `/SILENT`, `/VERYSILENT` | Ohne Assistent (mit oder ohne Fortschrittsfenster) |
| `/SUPPRESSMSGBOXES` | Keine Meldungsfenster im stillen Modus |
| `/TASKS="desktopicon"` | Desktop-Verknüpfung anlegen; ohne den Parameter gibt es keine |
| `/NOICONS` | Kein Startmenü-Eintrag |
| `/LOG="C:\Pfad\setup.log"` | Protokolldatei schreiben |

Beispiel: `Hoplix-0.2.0-windows-x64-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /ALLUSERS /TASKS="desktopicon"`

Einstellungen wie Sprache, Ansicht oder Editor gelten pro Benutzer und werden nicht über den Installer gesetzt. Die Deinstallation entfernt Programm und Verknüpfungen, lässt aber deine Einstellungen, Server und vertrauenswürdigen Serverschlüssel in `%APPDATA%\Hoplix` und die in der Windows-Anmeldeinformationsverwaltung gespeicherten Passwörter stehen.


### Bedienung

- Jeder lokale Ordner und jeder Server öffnet sich in einem eigenen Tab (moderne Ansicht), oder lokaler Ordner und Server stehen in zwei Bereichen nebeneinander (klassische Ansicht). Zieh Dateien auf einen anderen Tab oder Bereich oder nutze **Kopieren nach …**, um hochzuladen, herunterzuladen oder von einem Server zum anderen zu kopieren.
- **Verbinden** öffnet eine Verbindung über SFTP, SCP, FTP, FTPS, WebDAV oder S3 in einem neuen Tab; **Server** verwaltet deine Server in Gruppen mit Anmeldung, Jump-Host, Proxy und erweiterten Einstellungen.
- Der Bereich **Übertragungen** unten zeigt die Warteschlange mit Fortschritt, Pausieren, Fortsetzen und Wiederholen, den Verlauf und die Ergebnisse der Prüfsummen.
- **Vergleichen** (Strg+D) markiert die Unterschiede zwischen zwei Ordnern, **Synchronisieren…** (Strg+Umschalt+D) kopiert zwischen ihnen, und **Server-Ordner aktuell halten …** lädt lokale Änderungen von selbst hoch.
- **Bearbeiten** (F4) öffnet eine Datei in deinem Editor und bietet bei Dateien vom Server an, die gespeicherten Änderungen hochzuladen; **Vorschau** (F3) zeigt Textdateien neben der Liste.
- **Befehle** (Strg+K) öffnet die Befehlspalette, ein Rechtsklick das Kontextmenü; die *Einstellungen* enthalten Aussehen, Sprache, Ansicht sowie Optionen für Übertragungen und Verbindungen.

<p><img src="assets/sites-light-de.png" alt="Die Serververwaltung mit den Gruppen Kunden, Projekt, Privat und Arbeit und Beispielservern für SFTP, SCP, FTPS, WebDAV und S3" width="70%"></p>

Die [ausführliche Anleitung](https://github.com/TripleT3005/Hoplix/blob/main/docs/usage.de.md) beschreibt jede Funktion und Einstellung.

#### Tastenkürzel

Die Kürzel wirken in der Dateiliste, nicht während du in ein Textfeld tippst.

| Tasten | Aktion |
| --- | --- |
| Strg+K | Befehlspalette |
| Eingabe | Ausgewählten Ordner oder ausgewählte Datei öffnen |
| F4 | Ausgewählte Datei im externen Editor bearbeiten |
| F3 | Vorschau ein- oder ausblenden |
| Rücktaste, Alt+↑ | Übergeordneter Ordner |
| F5 | Aktualisieren |
| F2 | Umbenennen |
| Entf | Löschen (mit Rückfrage) |
| ↑, ↓, Bild ↑, Bild ↓, Pos1, Ende | Auswahl bewegen; mit Umschalt erweitern |
| Strg+A | Alles auswählen |
| Strg+F | Liste filtern (Esc leert den Filter) |
| Strg+Umschalt+F | In Unterordnern suchen |
| Alt+←, Alt+→, Zurück- und Vorwärts-Taste der Maus | Zurück, vorwärts |
| Strg+B | Lesezeichen für den aktuellen Ordner |
| Strg+Umschalt+C | Pfade der Auswahl kopieren |
| Menütaste, Umschalt+F10 | Kontextmenü der Auswahl |
| Alt+Eingabe | Eigenschaften und Berechtigungen |
| Strg+D | Ordner vergleichen bzw. Vergleich beenden |
| Strg+Umschalt+D | Ordner synchronisieren |
| Strg+T, Strg+W | Neuer Tab, Tab schließen |
| Strg+Tab, Strg+Umschalt+Tab | Nächster, vorheriger Tab |
| Esc | Dialog, Palette oder Seite schließen; Filter leeren |

Strg+F und Strg+Umschalt+F wirken auch, während ein Textfeld den Fokus hat. Hat das Filterfeld den Fokus, bewegen die Pfeiltasten und Eingabe trotzdem die Auswahl in der Liste bzw. öffnen den Eintrag.

Das sind die Vorgaben: Unter **Einstellungen → Tastenkürzel** änderst, entfernst oder ergänzt du Kürzel (bis zu zwei pro Aktion, auch für Aktionen ohne Kürzel wie *Einstellungen* oder *Server-Ordner aktuell halten …*).

#### Kommandozeile

`hoplix-cli` bietet dieselben Vorgänge ohne Fenster:

```sh
hoplix-cli ls sftp://user@example.com/var/www --key ~/.ssh/id_ed25519
hoplix-cli sync -r website sftp://user@example.com/var/www --key id_ed25519 --delete --exclude "*.tmp" --dry-run
```

Alle Befehle, Ziele und Optionen beschreibt [docs/cli.de.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/cli.de.md).

### Funktionsweise

- `crates/hoplix-core` legt eine gemeinsame Schnittstelle für Dateisysteme fest und enthält das lokale Dateisystem, SFTP, SCP, FTP/FTPS, WebDAV und S3, alles in reinem Rust; `crates/hoplix-app` enthält die Oberfläche mit iced, `crates/hoplix-cli` das Kommandozeilenwerkzeug.
- HTTP für WebDAV, S3 und die Update-Prüfung, die XML- und JSON-Leser, die Proxys SOCKS5 und HTTP CONNECT und die AWS-Signatur sind kleine eigene Implementierungen, ohne HTTP-, XML- oder AWS-Crate; TLS nutzt `rustls` mit dem Zertifikatsspeicher des Systems.
- Die Übertragungswarteschlange reicht jede Datei in Blöcken von 128 KiB von der Quelle zum Ziel durch, Kopien zwischen zwei Servern berühren daher nie die lokale Festplatte; sie kümmert sich um Parallel- und Tempolimits, Wiederholungen, Fortsetzen und Prüfsummen.
- Vergleichen und Synchronisieren ordnen die Einträge beider Ordner über den Namen zu und vergleichen Größe und Änderungszeit; eine Synchronisierung erstellt zuerst einen Plan. Server-Ordner aktuell halten liest den lokalen Ordner bei jeder Prüfung, ohne Dateisystem-Benachrichtigungen. Jeder Zielpfad wird geprüft, damit nie etwas außerhalb des gewählten Ordners geschrieben wird.
- Server werden ohne Passwörter gespeichert; gespeicherte Passwörter landen im Schlüsselbund des Systems oder in `secrets.vault`, verschlüsselt mit AES-256-GCM und einem mit PBKDF2-HMAC-SHA256 aus dem Master-Passwort abgeleiteten Schlüssel.

Einzelheiten zu jedem Protokoll, zur Warteschlange, zu den gespeicherten Dateien und zum Bauen: [docs/how-it-works.de.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/how-it-works.de.md).

### Datenschutz

Hoplix verbindet sich mit den Servern, die du selbst eingibst, und für die Update-Prüfung mit GitHub; es gibt keine Telemetrie.

- **Update-Prüfung (nur die App, nicht `hoplix-cli`):** Hoplix sendet eine HTTPS-GET-Anfrage an `api.github.com` für `/repos/TripleT3005/Hoplix/releases?per_page=10`, die Liste der neuesten Hoplix-Versionen. Antwortet GitHub mit einer Weiterleitung, folgt Hoplix ihr höchstens dreimal und nur zu `github.com` oder dessen Subdomains. Das geschieht einmal am Tag ein paar Sekunden nach dem Start, solange *Automatisch nach Updates suchen* an ist, und immer, wenn du auf *Jetzt prüfen* klickst; mit ausgeschalteter automatischer Prüfung kontaktiert Hoplix GitHub nur bei *Jetzt prüfen*. Die Anfrage enthält nur die Header `Host`, `User-Agent: Hoplix/<Version>` (die installierte Version) und `Connection: close`: keine Cookies, keine Kennung, keine Angaben zu deinem System, deinen Einstellungen oder deinen Servern. Wie bei jeder Verbindung sieht GitHub deine IP-Adresse. Hoplix empfängt die Versionsliste (Version, Adresse der Release-Seite, Kennzeichen für Entwurf und Vorabversion; alles andere wird ignoriert), liest höchstens 1 MiB und bricht nach 15 Sekunden ab. In `settings.conf` speichert Hoplix den Zeitpunkt der letzten Prüfung, die neueste bekannte Version mit ihrer Release-Seite und die Version, auf die es zuletzt hingewiesen hat. *Release-Seite öffnen* und der Link in der Statusleiste öffnen die Release-Seite auf `github.com` in deinem Standardbrowser; Hoplix selbst lädt nichts herunter.

- **SFTP:** Hoplix baut eine SSH-Verbindung zum eingegebenen Server und Port auf. Gesendet werden dein Benutzername und entweder dein Passwort oder eine mit deinem privaten Schlüssel erzeugte Signatur; der Schlüssel selbst verlässt deinen Rechner nie. Alles Weitere (Ordnerlisten, herunter- oder hochgeladene Dateien, Umbenennen, Löschen) läuft nur über diese verschlüsselte Verbindung.
- **SCP:** dieselbe SSH-Verbindung wie bei SFTP. Statt des SFTP-Subsystems führt Hoplix darüber Befehle aus: `scp -f`/`scp -t` zum Herunter- und Hochladen, `ls -lanb --time-style=+%s` für Ordnerlisten und Details, `pwd` für den Home-Ordner, `mkdir`, `rmdir`, `rm`, `mv`, `chmod` und `touch` für die passenden Aktionen und für Prüfsummen einmal eine Prüfung, welche von `sha256sum`, `sha1sum` und `md5sum` vorhanden sind, und dann dieses Programm mit dem Dateipfad. Jeder Pfad steht in einfachen Anführungszeichen, Namen werden also nie von der Shell ausgewertet. Befehle, Pfade und Dateiinhalte laufen nur über die verschlüsselte SSH-Verbindung.
- **Anmeldefragen:** Die Antworten, die du im Anmeldedialog (oder mit `hoplix-cli` im Terminal) eingibst, gehen nur an den fragenden Server oder Jump-Host, über dessen verschlüsselte SSH-Verbindung, und werden nicht gespeichert. Das gespeicherte Passwort wird nur auf eine Frage geschickt, die genau `Password:` (oder `user@host's password:`) lautet, höchstens einmal pro Anmeldeversuch und nie wieder, nachdem der Server es abgelehnt hat.
- **WebDAV über HTTPS:** Hoplix öffnet TLS-Verbindungen zu dem Server und Port, die du eingegeben hast, und sendet pro Aktion eine HTTP-Anfrage (`PROPFIND`, `GET`, `PUT`, `MKCOL`, `DELETE`, `MOVE`, bei Nextcloud und ownCloud auch `PROPPATCH`) für die Pfade, mit denen du arbeitest. Jede Anfrage enthält `Host`, `User-Agent: Hoplix/<Version>`, sobald der Server eine Anmeldung verlangt hat einen `Authorization`-Header, und die Header, die die Aktion braucht (`Depth`, `Content-Type`, `Range`, `Destination`, `Overwrite`, `Transfer-Encoding`, `Expect`, `Accept-Encoding`). Bei Digest wird nur ein Hash deines Passworts gesendet, bei Basic gehen Benutzername und Passwort base64-kodiert mit, beides innerhalb der verschlüsselten Verbindung. Cookies werden weder gespeichert noch gesendet. Das Zertifikat wird wie bei FTPS geprüft.
- **WebDAV über HTTP:** dieselben Anfragen, aber **unverschlüsselt**: Ordnerlisten und Dateiinhalte können unterwegs mitgelesen werden, bei Basic-Anmeldung auch dein Passwort (bei Digest nur ein Hash davon).
- **FTPS:** wie FTP unten, aber die Steuerverbindung und alle Datenverbindungen sind mit TLS verschlüsselt. Zur Prüfung des Zertifikats kann das System Sperrinformationen abrufen, wie bei anderen Programmen auch.
- **S3:** Hoplix sendet HTTPS-Anfragen (HTTP nur mit *Unverschlüsseltes HTTP* oder einem `http://`-Endpunkt) an den eingegebenen Endpunkt oder an `s3.<Region>.amazonaws.com`. Jede Anfrage ist mit AWS Signature Version 4 signiert und enthält deine Zugriffsschlüssel-ID, das Datum, die Region und eine aus deinem geheimen Zugriffsschlüssel berechnete Signatur; das Geheimnis selbst wird nie gesendet. Ein Sitzungstoken geht im Header `x-amz-security-token` mit. Die Anfragen nennen den Bucket und die Objektschlüssel (Pfade), die du auflistest, liest, hochlädst, umbenennst oder löschst, und enthalten die Dateiinhalte und den Header `User-Agent: Hoplix/<Version>`. Über HTTP können Dateiinhalte, Objektschlüssel und die Zugriffsschlüssel-ID unterwegs mitgelesen werden, und eine abgefangene Anfrage ließe sich bis zu 15 Minuten lang wiederholen. Der geheime Zugriffsschlüssel wird wie ein Passwort gespeichert, nur mit *Geheimen Zugriffsschlüssel speichern*; `sites.conf`, `recent.conf` und `queue.conf` enthalten Endpunkt, Port, Bucket, Region, die Adressierung, die HTTP-Wahl und die Zugriffsschlüssel-ID, nie das Geheimnis oder ein Sitzungstoken.
- **FTP:** Benutzername, Passwort, Ordnerlisten und Dateiinhalte werden **unverschlüsselt** übertragen und können unterwegs mitgelesen werden. Bei anonymer Anmeldung (`ftp://` ohne Benutzer in `hoplix-cli`) wird `anonymous@` als Passwort gesendet.
- **Aktives FTP und Keep-alive:** Im aktiven FTP-Modus öffnet Hoplix für jede Übertragung einen Port auf deinem Computer und teilt dem Server die lokale Adresse und den Port mit; nur der Server darf sich damit verbinden. Das Keep-alive sendet ein SSH-Keep-alive bzw. `NOOP` an den Server, mit dem du verbunden bist, sonst nichts.
- **Prüfsummen:** Mit *Nach der Übertragung prüfen* (oder `--verify`) fragt Hoplix den Server nach der Prüfsumme jeder kopierten Datei: bei FTP und FTPS mit `OPTS HASH` und `HASH`, `XSHA256`, `XSHA1`, `XMD5` oder `XCRC` und dem Dateipfad, bei SFTP einmal über einen zweiten SFTP-Kanal nach den angebotenen Erweiterungen und dann mit `check-file-name` oder `md5-hash` und dem Dateipfad. Zurück kommt nur die Prüfsumme; dafür wird kein Dateiinhalt gesendet und, außer bei SCP (siehe oben), kein Befehl auf dem Server ausgeführt. WebDAV bietet keine Prüfsummen, deshalb wird nur die Größe verglichen. Dateien auf deinem Computer werden lokal gehasht.
- **Proxy:** Mit Proxy verbindet sich Hoplix nur mit dem Proxy, und der Proxy verbindet sich mit dem Server. Der Proxy sieht deine IP-Adresse, Hostnamen und Port des Servers, wann und wie lange du verbunden bist und wie viele Daten fließen. Benutzername und Passwort für den Proxy gehen unverschlüsselt an ihn (bei SOCKS5 im Klartext, bei HTTP CONNECT base64-kodiert im Header `Proxy-Authorization`, also genauso lesbar). SFTP, FTPS und WebDAV über HTTPS bleiben durch den Proxy verschlüsselt; bei einfachem FTP oder WebDAV über HTTP kann der Proxy alles mitlesen, auch dein Passwort (bei WebDAV mit Digest-Anmeldung nur einen Hash davon).
- **Jump-Host:** Der Jump-Host bekommt deinen Benutzernamen und dein Passwort oder die Schlüsselsignatur für ihn und sieht Hostnamen und Port des Ziels, wann du verbunden bist und wie viele Daten fließen. Die Sitzung mit dem Ziel ist von Hoplix bis zum Ziel verschlüsselt, der Jump-Host kann also weder deine Dateien noch deine Anmeldung am Ziel lesen.
- **SSH-Agent:** Mit der Anmeldung *SSH-Agent* oder `--agent` fragt Hoplix den Agenten auf deinem Computer nach seinen öffentlichen Schlüsseln und lässt ihn die Anmeldung signieren; sonst liest Hoplix nichts aus dem Agenten. Der Server sieht den öffentlichen Schlüssel jedes Schlüssels, den Hoplix probiert, bis einer angenommen wird.
- **SSH-Schlüssel:** Das Erzeugen eines Schlüssels geschieht nur auf deinem Computer, ohne Netzwerkzugriff. Die Datei des privaten Schlüssels bekommt unter Linux die Rechte 600; unter Windows erbt sie die Rechte ihres Ordners, in `%USERPROFILE%\.ssh` können sie also nur du, SYSTEM und die Administratoren lesen. *Öffentlichen Schlüssel auf den Server übertragen …* und `copy-id` verbinden sich nur, wenn du es willst, mit dem Server des Eintrags und dessen Anmeldung, lesen dort `~/.ssh/authorized_keys` und hängen die Zeile des öffentlichen Schlüssels an; privater Schlüssel und Passphrase werden nie gesendet. Das dafür eingegebene Passwort wird einmal verwendet und nicht gespeichert.
- **Gespeichert** werden die Einstellungsdatei, `session.conf` mit den Ordnern deiner offenen Tabs und der Fensterposition, die Datei `known_hosts` mit den Schlüsseln der Server, denen du immer vertraust, die Datei `trusted_certificates` mit den Zertifikats-Fingerabdrücken, denen du immer vertraust, und `sites.conf` mit deinen Servern samt Jump-Host und Proxy (ohne Passwörter). `bookmarks.conf` und die Lesezeichen in `sites.conf` enthalten Namen und Pfade der Ordner mit Lesezeichen. `recent.conf` enthält die letzten 10 Verbindungen ohne gespeicherten Server (Protokoll, Server, Port, Benutzername, Anmeldeart, Pfad der Schlüsseldatei und WebDAV-Basispfad sowie Adresse, Port, Benutzername und Anmeldeart eines Jump-Hosts oder Proxys, nie Passwort oder Passphrase), solange *Letzte Verbindungen merken* an ist. `queue.conf` enthält die unfertigen Übertragungen, solange *Unfertige Übertragungen wiederherstellen* an ist: lokale Pfade, Server-IDs oder bei Verbindungen ohne gespeicherten Server dieselben Verbindungsangaben wie `recent.conf`, die kopierten Ordner und Dateien und wie weit sie gekommen sind, nie Passwort oder Passphrase. `history.conf` enthält bis zur gewählten Zahl abgeschlossener Übertragungen, solange *Übertragungsverlauf führen* an ist: Zeit, Richtung, Quelle und Ziel als `benutzer@server:pfad` oder lokaler Pfad (ohne Passwörter, URLs ohne Zugangsdaten), Größe, Dauer, Ergebnis mit Fehlermeldung und das Ergebnis der Prüfsumme. Exporte des Verlaufs landen nur in der Datei, die du angibst. Passwörter und Passphrasen werden nur gespeichert, wenn du *Passwort speichern* ankreuzt, und nur in der Windows-Anmeldeinformationsverwaltung, im Schlüsselbund des Systems unter Linux oder in der verschlüsselten `secrets.vault`, nie im Klartext. Im portablen Modus liegen alle diese Dateien im Ordner `config` neben dem Programm, wer den Ordner (etwa den USB-Stick) hat, hat also auch sie; die Passwörter bleiben durch das Master-Passwort geschützt. Nichts davon wird irgendwohin gesendet.
- **Exportierte Serverlisten** werden nur dort gespeichert, wo du es wählst. Eine Datei ohne Passwörter ist unverschlüsselter Text: Wer sie bekommt, kann deine Serveradressen, Ports, Benutzernamen, Pfade der Schlüsseldateien, Ordner und Notizen lesen, aber keine Passwörter. Eine Datei mit Passwörtern ist mit dem von dir gewählten Passwort verschlüsselt; bewahre dieses Passwort gut auf, Hoplix kann es nicht wiederherstellen.
- **Suche, Ordnergröße und Berechtigungen** lesen nur Ordner bzw. lesen oder ändern Berechtigungen auf dem Server oder Rechner des Tabs, über die schon offene Verbindung; eine weitere Verbindung entsteht dabei nicht.
- **Vorschau:** Dateien auf einem Server werden nur gelesen, solange die Vorschau offen ist und die Auswahl ruht, höchstens 256 KiB pro Datei, über die schon offene Verbindung und nur in den Arbeitsspeicher; Hoplix schreibt davon nichts auf die Festplatte und vergisst es, sobald sich die Auswahl ändert. Lokale Dateien werden genauso gelesen. Abgelegte Dateien werden nur in den Ordner hochgeladen oder kopiert, auf dem du sie ablegst. *Pfad kopieren* legt die Pfade in die Zwischenablage deines Systems, wo andere Programme sie lesen können.
- Lokal liest Hoplix nur die Ordner, die du öffnest oder durchsuchst. Dateien vom Server, die du öffnest oder bearbeitest, werden in einen Ordner `hoplix-edit-…` im temporären Ordner deines Benutzerkontos kopiert und beim Beenden gelöscht; nach einem Absturz zurückgebliebene Ordner löscht Hoplix beim nächsten Start, sobald der Prozess, der sie angelegt hat, nicht mehr läuft; beim Öffnen startet Hoplix nur das Standardprogramm oder den eingestellten Editor.

<!-- web:skip -->

### Bauen

Benötigt Rust 1.89 oder neuer.
Unter Debian oder Ubuntu vorher `pkg-config`, `libxkbcommon-dev` und `libwayland-dev` installieren.

```sh
cargo build --release
```

Das Programm liegt unter `target/release/hoplix` (unter Windows `hoplix.exe`); der Ordner `lang` gehört daneben. Das Kommandozeilenwerkzeug ist `target/release/hoplix-cli`.

Tests: `cargo test`. Integrationstests gegen Testserver, die Hilfsskripte, die Sprachliste, die Lizenzliste und der Release-Ablauf stehen (auf Englisch) in [docs/development.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/development.md).

<!-- /web:skip -->

### Lizenz

Copyright © TripleT3005. Hoplix ist freie Software: Du kannst sie unter den Bedingungen der [GNU General Public License](LICENSE), wie von der Free Software Foundation veröffentlicht, weitergeben und/oder verändern, entweder gemäß Version 3 der Lizenz oder (nach deiner Wahl) jeder späteren Version. Hoplix wird in der Hoffnung verbreitet, dass es nützlich ist, aber ohne jede Gewährleistung; Einzelheiten stehen in der Lizenz.

Versionen bis einschließlich 0.6.2 wurden unter der MIT-Lizenz veröffentlicht und bleiben unter ihr verfügbar.

Der Name Hoplix und das Logo sind nicht Teil der Lizenz: Veränderte Versionen und verkaufte Kopien dürfen sie nicht verwenden.

Release-Pakete, Installer und Linux-Pakete enthalten `THIRD-PARTY-LICENSES.txt` mit den Lizenzen aller Fremdkomponenten, die in Hoplix eingebaut sind. Die CI schlägt fehl, wenn eine Abhängigkeit eine Lizenz verwendet, die nicht auf der Liste erlaubter Lizenzen in [`scripts/third_party_licenses.py`](scripts/third_party_licenses.py) steht.
