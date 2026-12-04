# <img src="assets/icons/icon.svg" alt="" width="40" height="40" align="center"> Hoplix

<!-- web:skip -->
[English](#english) · [Deutsch](#deutsch)
<!-- /web:skip -->

## English

Hoplix is a file transfer client for Windows and Linux, written in Rust with [iced](https://iced.rs). It connects to SFTP, SCP, FTP, FTPS and WebDAV servers and to Amazon S3 or S3-compatible storage, transfers files and whole folders, compares and synchronises folders and opens files in external programs. A command-line tool, `hoplix-cli`, uses the same core.

> **Work in progress:** Hoplix is at an early stage of development. Features, settings files and the user interface may still change.

> Feedback and bug reports are welcome as [issues](../../issues). Not affiliated with or endorsed by Microsoft, the GNOME project, KDE, Nextcloud or ownCloud. Windows is a trademark of the Microsoft group of companies.

<p>
  <img src="assets/screenshot-light.png" alt="Hoplix in light mode with tabs for a local demo folder and two demo servers, the context menu open on a file and the transfers panel with a running download" width="49%">
  <img src="assets/screenshot-dark.png" alt="Hoplix in dark mode with tabs for a local demo folder and two demo servers, the context menu open on a file and the transfers panel with a running download" width="49%">
</p>

### Features
- SFTP, SCP, FTP, FTPS (explicit and implicit TLS), WebDAV and S3 (Amazon S3 and compatible), with SSH agent, one-time codes and other SSH sign-in questions, jump host or SSH relay and SOCKS5 or HTTP proxy
- Site manager with folders, export and import; passwords in the system keyring or a file encrypted with a master password
- Transfer queue with resume, parallel and speed limits, a history and optional checksum checks
- Compare and synchronise folders, locally and on servers
- Keep a server folder up to date: watch a local folder and upload changes automatically
- Rename many files at once with patterns, counters, find and replace, and a live preview
- Edit files from servers in an external editor and upload the saved changes
- Preview of text files next to the file list
- Modern layout with tabs or classic layout with two panes
- Light and dark mode with eight accent colours or your own, English and German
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

The Linux programs need the C library (glibc 2.35 or newer, as in Ubuntu 22.04, Debian 12 and Fedora 36) and, for the window, the libraries for X11 and Wayland (`libxkbcommon`, `libwayland-client`, `libX11`, `libX11-xcb`, `libXcursor`, `libXi`, `libxkbcommon-x11`); the packages pull them in. EGL (`libegl1`, `libwayland-egl1`) is recommended for drawing with the graphics card; without it, Hoplix draws in software. The CA certificates of the system (`ca-certificates`) are recommended as well, so that certificates of public servers are recognised as valid; without them, every certificate has to be trusted once, like a self-signed one.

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

<p><img src="assets/sites-light.png" alt="The site manager with the groups Customers, Project, Private and Work, demo sites for SFTP, SCP, FTPS, WebDAV and S3 and the editor open for an SFTP site with key sign-in" width="70%"></p>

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
| Shift+F2 | Rename multiple… (with one selected entry: Rename) |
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
- HTTP for WebDAV, S3 and the update check uses `hyper` (HTTP/1.1 only), XML from servers is read with `quick-xml` and the release list with `serde_json`. The SOCKS5 and HTTP CONNECT proxies and the AWS signature are small in-house implementations, without an AWS SDK; TLS uses `rustls` with the system certificate store.
- The transfer queue streams every file from the source to the target in 128 KiB blocks, so copies between two servers never touch the local disk; it handles parallel and speed limits, retries, resuming and checksums.
- Comparing and synchronising match both folders by name and compare size and modification time; a sync builds a plan first. Keeping a server folder up to date reads the local folder at each check, without file system notifications. Every target path is checked so that nothing is written outside the chosen folder.
- Sites are stored without passwords; saved passwords go to the system keyring or to `secrets.vault`, encrypted with AES-256-GCM and a key derived from the master password with PBKDF2-HMAC-SHA256.

Details on every protocol, the queue, the stored files and the build: [docs/how-it-works.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/how-it-works.md).

### Privacy

Hoplix has no telemetry: it connects only to the servers you enter and, for the update check, to GitHub.

- **Update check (app only):** once a day and on *Check now*, an HTTPS request to `api.github.com` for the list of Hoplix releases; it sends only the installed version in the `User-Agent`, no identifier or system data. It can be turned off in the settings; `hoplix-cli` never checks.
- **SFTP and SCP:** an encrypted SSH connection to the server you entered; it sends your user name and your password or a key signature (never the key), and folder listings, file contents and, for SCP, shell commands with quoted paths go only through it.
- **Sign-in questions:** your answers go only to the server or jump host that asked and are not stored; the saved password is sent only to an exact `Password:` prompt, at most once per sign-in attempt.
- **WebDAV:** one HTTP request per action to the server you entered; over HTTPS encrypted, over HTTP **unencrypted**, including the password with Basic sign-in. No cookies.
- **FTP and FTPS:** FTP sends user name, password, listings and files **unencrypted**; FTPS encrypts all of it with TLS. Checksums are asked from the server and only the checksum comes back.
- **S3:** HTTPS requests to your endpoint or `s3.<region>.amazonaws.com`, signed with AWS Signature Version 4; the access key ID is sent, the secret access key never.
- **Proxy:** Hoplix connects only to the proxy, which sees your IP address, the target server and the amount of data; the proxy sign-in is readable, encrypted protocols stay encrypted.
- **Jump host:** gets your sign-in for it and sees the target's host name and port, but cannot read your files or your sign-in at the target.
- **SSH relay:** ends the encryption itself, gets both passwords and can read the files you transfer; use one only if you trust its operator.
- **SSH agent:** Hoplix asks the local agent only for its public keys and a signature for the sign-in.
- **Keeping a server folder up to date:** reads only the chosen local folder and uploads changes to the server of that tab; there are no other network accesses.
- **Stored locally:** settings, sites, bookmarks, known hosts and trusted certificates, and, if turned on, recent connections, unfinished transfers and the transfer history, all without passwords. Passwords are saved only with *Save password*, in the Windows Credential Manager, the Linux system keyring or the encrypted `secrets.vault`. Nothing of this is sent anywhere.

Full details: [docs/privacy.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/privacy.md).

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

The name Hoplix and its logo are not part of the license: modified versions, and copies that are sold, must not use them.

Release packages, the installer and the Linux packages include `THIRD-PARTY-LICENSES.txt` with the licenses of all third-party components built into Hoplix. The CI fails if a dependency uses a license that is not on the allow list in [`third_party_licenses.py`](https://github.com/TripleT3005/TripleT3005/blob/main/scripts/third_party_licenses.py).

## Deutsch

Hoplix ist ein Client zur Dateiübertragung für Windows und Linux, geschrieben in Rust mit [iced](https://iced.rs). Er verbindet sich mit SFTP-, SCP-, FTP-, FTPS- und WebDAV-Servern sowie mit Amazon S3 oder S3-kompatiblem Speicher, überträgt Dateien und ganze Ordner, vergleicht und synchronisiert Ordner und öffnet Dateien in externen Programmen. Das Kommandozeilenwerkzeug `hoplix-cli` nutzt denselben Kern.

> **Work in progress:** Hoplix steht noch am Anfang der Entwicklung. Funktionen, Einstellungsdateien und Oberfläche können sich noch ändern.

> Rückmeldungen und Fehlerberichte gern als [Issue](../../issues). Keine Verbindung zu Microsoft, dem GNOME-Projekt, KDE, Nextcloud oder ownCloud und nicht von ihnen unterstützt. Windows ist eine Marke der Microsoft-Unternehmensgruppe.

<p>
  <img src="assets/screenshot-light-de.png" alt="Hoplix im hellen Modus mit Tabs für einen lokalen Beispielordner und zwei Beispielserver, dem geöffneten Kontextmenü einer Datei und dem Übertragungsbereich mit einem laufenden Download" width="49%">
  <img src="assets/screenshot-dark-de.png" alt="Hoplix im dunklen Modus mit Tabs für einen lokalen Beispielordner und zwei Beispielserver, dem geöffneten Kontextmenü einer Datei und dem Übertragungsbereich mit einem laufenden Download" width="49%">
</p>

### Funktionen
- SFTP, SCP, FTP, FTPS (explizites und implizites TLS), WebDAV und S3 (Amazon S3 und kompatible), mit SSH-Agent, Einmalcodes und anderen SSH-Anmeldefragen, Jump-Host oder SSH-Relay und SOCKS5- oder HTTP-Proxy
- Serververwaltung mit Ordnern, Export und Import; Passwörter im Schlüsselbund des Systems oder in einer mit einem Master-Passwort verschlüsselten Datei
- Übertragungswarteschlange mit Fortsetzen, Parallel- und Tempolimits, Verlauf und optionaler Prüfsummenprüfung
- Ordner vergleichen und synchronisieren, lokal und auf Servern
- Server-Ordner aktuell halten: einen lokalen Ordner beobachten und Änderungen automatisch hochladen
- Viele Dateien auf einmal umbenennen, mit Mustern, Zähler, Suchen und Ersetzen und Live-Vorschau
- Dateien von Servern in einem externen Editor bearbeiten und die gespeicherten Änderungen hochladen
- Vorschau von Textdateien neben der Dateiliste
- Moderne Ansicht mit Tabs oder klassische Ansicht mit zwei Bereichen
- Heller und dunkler Modus mit acht Akzentfarben oder einer eigenen, Englisch und Deutsch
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

Die Linux-Programme brauchen die C-Bibliothek (glibc 2.35 oder neuer, wie in Ubuntu 22.04, Debian 12 und Fedora 36) und für das Fenster die Bibliotheken für X11 und Wayland (`libxkbcommon`, `libwayland-client`, `libX11`, `libX11-xcb`, `libXcursor`, `libXi`, `libxkbcommon-x11`); die Pakete ziehen sie mit. EGL (`libegl1`, `libwayland-egl1`) wird empfohlen, damit die Grafikkarte zeichnet; ohne zeichnet Hoplix in Software. Ebenfalls empfohlen sind die CA-Zertifikate des Systems (`ca-certificates`), damit Zertifikate öffentlicher Server als gültig erkannt werden; ohne sie muss jedes Zertifikat einmal bestätigt werden, wie ein selbst signiertes.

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

<p><img src="assets/sites-light-de.png" alt="Die Serververwaltung mit den Gruppen Kunden, Projekt, Privat und Arbeit, Beispielservern für SFTP, SCP, FTPS, WebDAV und S3 und dem geöffneten Editor für einen SFTP-Server mit Schlüsselanmeldung" width="70%"></p>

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
| Umschalt+F2 | Mehrere umbenennen … (bei einem ausgewählten Eintrag: Umbenennen) |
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
- HTTP für WebDAV, S3 und die Update-Prüfung nutzt `hyper` (nur HTTP/1.1), XML von Servern liest `quick-xml` und die Release-Liste `serde_json`. Die Proxys SOCKS5 und HTTP CONNECT und die AWS-Signatur sind kleine eigene Implementierungen, ohne AWS-SDK; TLS nutzt `rustls` mit dem Zertifikatsspeicher des Systems.
- Die Übertragungswarteschlange reicht jede Datei in Blöcken von 128 KiB von der Quelle zum Ziel durch, Kopien zwischen zwei Servern berühren daher nie die lokale Festplatte; sie kümmert sich um Parallel- und Tempolimits, Wiederholungen, Fortsetzen und Prüfsummen.
- Vergleichen und Synchronisieren ordnen die Einträge beider Ordner über den Namen zu und vergleichen Größe und Änderungszeit; eine Synchronisierung erstellt zuerst einen Plan. Server-Ordner aktuell halten liest den lokalen Ordner bei jeder Prüfung, ohne Dateisystem-Benachrichtigungen. Jeder Zielpfad wird geprüft, damit nie etwas außerhalb des gewählten Ordners geschrieben wird.
- Server werden ohne Passwörter gespeichert; gespeicherte Passwörter landen im Schlüsselbund des Systems oder in `secrets.vault`, verschlüsselt mit AES-256-GCM und einem mit PBKDF2-HMAC-SHA256 aus dem Master-Passwort abgeleiteten Schlüssel.

Einzelheiten zu jedem Protokoll, zur Warteschlange, zu den gespeicherten Dateien und zum Bauen: [docs/how-it-works.de.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/how-it-works.de.md).

### Datenschutz

Hoplix hat keine Telemetrie: Es verbindet sich nur mit den Servern, die du eingibst, und für die Update-Prüfung mit GitHub.

- **Update-Prüfung (nur die App):** einmal am Tag und bei *Jetzt prüfen* eine HTTPS-Anfrage an `api.github.com` nach der Liste der Hoplix-Versionen; gesendet wird nur die installierte Version im `User-Agent`, keine Kennung und keine Angaben zum System. Sie lässt sich in den Einstellungen ausschalten; `hoplix-cli` prüft nie.
- **SFTP und SCP:** eine verschlüsselte SSH-Verbindung zum eingegebenen Server; gesendet werden Benutzername und Passwort oder eine Schlüsselsignatur (nie der Schlüssel), Ordnerlisten, Dateiinhalte und bei SCP Shell-Befehle mit Pfaden in Anführungszeichen laufen nur darüber.
- **Anmeldefragen:** Deine Antworten gehen nur an den fragenden Server oder Jump-Host und werden nicht gespeichert; das gespeicherte Passwort geht nur auf eine Frage, die genau `Password:` lautet, höchstens einmal pro Anmeldeversuch.
- **WebDAV:** pro Aktion eine HTTP-Anfrage an den eingegebenen Server; über HTTPS verschlüsselt, über HTTP **unverschlüsselt**, bei Basic-Anmeldung samt Passwort. Keine Cookies.
- **FTP und FTPS:** FTP sendet Benutzername, Passwort, Ordnerlisten und Dateien **unverschlüsselt**; FTPS verschlüsselt alles mit TLS. Prüfsummen werden beim Server erfragt, zurück kommt nur die Prüfsumme.
- **S3:** HTTPS-Anfragen an deinen Endpunkt oder `s3.<Region>.amazonaws.com`, signiert mit AWS Signature Version 4; die Zugriffsschlüssel-ID wird gesendet, der geheime Zugriffsschlüssel nie.
- **Proxy:** Hoplix verbindet sich nur mit dem Proxy, der deine IP-Adresse, den Zielserver und die Datenmenge sieht; die Proxy-Anmeldung ist lesbar, verschlüsselte Protokolle bleiben verschlüsselt.
- **Jump-Host:** bekommt deine Anmeldung für ihn und sieht Hostnamen und Port des Ziels, kann aber weder deine Dateien noch deine Anmeldung am Ziel lesen.
- **SSH-Relay:** beendet die Verschlüsselung selbst, bekommt beide Passwörter und kann die übertragenen Dateien lesen; nutze eines nur, wenn du seinem Betreiber vertraust.
- **SSH-Agent:** Hoplix fragt den lokalen Agenten nur nach seinen öffentlichen Schlüsseln und einer Signatur für die Anmeldung.
- **Server-Ordner aktuell halten:** liest nur den gewählten lokalen Ordner und lädt Änderungen auf den Server dieses Tabs hoch; weitere Netzwerkzugriffe gibt es dabei nicht.
- **Lokal gespeichert:** Einstellungen, Server, Lesezeichen, bekannte Hosts und vertraute Zertifikate sowie, falls eingeschaltet, letzte Verbindungen, unfertige Übertragungen und der Übertragungsverlauf, alles ohne Passwörter. Passwörter werden nur mit *Passwort speichern* gespeichert, in der Windows-Anmeldeinformationsverwaltung, im Schlüsselbund des Systems unter Linux oder in der verschlüsselten `secrets.vault`. Nichts davon wird irgendwohin gesendet.

Ausführlich: [docs/privacy.de.md](https://github.com/TripleT3005/Hoplix/blob/main/docs/privacy.de.md).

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

Der Name Hoplix und das Logo sind nicht Teil der Lizenz: Veränderte Versionen und verkaufte Kopien dürfen sie nicht verwenden.

Release-Pakete, Installer und Linux-Pakete enthalten `THIRD-PARTY-LICENSES.txt` mit den Lizenzen aller Fremdkomponenten, die in Hoplix eingebaut sind. Die CI schlägt fehl, wenn eine Abhängigkeit eine Lizenz verwendet, die nicht auf der Liste erlaubter Lizenzen in [`third_party_licenses.py`](https://github.com/TripleT3005/TripleT3005/blob/main/scripts/third_party_licenses.py) steht.
