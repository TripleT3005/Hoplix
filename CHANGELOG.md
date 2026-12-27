# Changelog

All notable changes to Hoplix, grouped by version in the style of [Keep a Changelog](https://keepachangelog.com/). The section of each version is used as its release notes. Changes on `dev` that are not released yet are collected under [Unreleased] and move into the section of the next version.

Alle wichtigen Änderungen an Hoplix, gegliedert nach Version im Stil von [Keep a Changelog](https://keepachangelog.com/de/). Der Abschnitt einer Version wird als ihre Release-Notizen verwendet. Änderungen auf `dev`, die noch nicht veröffentlicht sind, stehen unter [Unreleased] und wandern mit der nächsten Version in deren Abschnitt.

## [0.8.2] - 2026-12-27

### English

#### Changed

- Updated third-party components: russh 0.67.1, ssh-key 0.7.1, ssh-encoding 0.4.3, ssh-cipher 0.4.0, ml-kem 0.3.8, quick-xml 0.43.0, tokio 1.55.0, zbus 6.9.0, zlib-rs 0.6.10, swash 0.2.11 with skrifa 0.50.0 for drawing text. With the new russh, a compressed SSH connection (SFTP and jump host) ends with an error when the server ends the compressed data stream in the middle of the session; before, everything the server sent after that was lost without notice. ssh-key, ssh-encoding and ssh-cipher are now final releases instead of release candidates.
- On Linux, Hoplix now reads the system's light or dark mode from the desktop portal itself, through zbus 6. This drops mundy and zbus 5 with zvariant, zvariant_derive and zbus_names, which no longer receive updates.

#### Security

- An SSH server (SFTP and jump host) could make Hoplix use more and more memory by opening channels that Hoplix had not asked for. Hoplix now refuses them (GHSA-m769-ww2m-fh88 in russh).
- Hoplix now ends an SSH connection when the server presents a different key while the connection is running. Before, the key was only checked when connecting, and a later change went unnoticed (GHSA-2g9f-8rqf-xc75 in russh).
- Linux: updated rustix to 1.1.7, which fixes three security advisories rated low.

### Deutsch

#### Geändert

- Fremdkomponenten aktualisiert: russh 0.67.1, ssh-key 0.7.1, ssh-encoding 0.4.3, ssh-cipher 0.4.0, ml-kem 0.3.8, quick-xml 0.43.0, tokio 1.55.0, zbus 6.9.0, zlib-rs 0.6.10, swash 0.2.11 mit skrifa 0.50.0 zum Zeichnen von Text. Mit dem neuen russh bricht eine komprimierte SSH-Verbindung (SFTP und Jump-Host) mit einem Fehler ab, wenn der Server den komprimierten Datenstrom mitten in der Sitzung beendet; bisher ging alles, was der Server danach sendete, unbemerkt verloren. ssh-key, ssh-encoding und ssh-cipher sind jetzt fertige Versionen statt Vorabversionen.
- Unter Linux liest Hoplix den hellen oder dunklen Modus des Systems jetzt selbst über das Desktop-Portal, mit zbus 6. Dadurch entfallen mundy und zbus 5 mit zvariant, zvariant_derive und zbus_names, die keine Updates mehr bekommen.

#### Sicherheit

- Ein SSH-Server (SFTP und Jump-Host) konnte den Speicherverbrauch von Hoplix immer weiter wachsen lassen, indem er Kanäle öffnete, die Hoplix nicht angefordert hatte. Hoplix lehnt sie jetzt ab (GHSA-m769-ww2m-fh88 in russh).
- Hoplix beendet eine SSH-Verbindung jetzt, wenn der Server während der laufenden Verbindung einen anderen Schlüssel vorlegt. Bisher wurde der Schlüssel nur beim Verbinden geprüft, und ein späterer Wechsel blieb unbemerkt (GHSA-2g9f-8rqf-xc75 in russh).
- Linux: rustix auf 1.1.7 aktualisiert; das behebt drei niedrig eingestufte Sicherheitsmeldungen.

## [0.8.1] - 2026-12-13

### English

#### Changed

- The privacy page now also names the `X-OC-MTime` and `Content-Length` headers of WebDAV uploads, the FTP commands Hoplix sends after signing in, the anonymous sign-in of the app and everything that a site list exported without passwords contains.
- Updated third-party components: crc32fast 1.5.6, jiff 1.1.1, quick-xml 0.42.0, russh 0.66.1, rustls 0.23.49.

#### Fixed

- Copying a file onto itself no longer empties it. This happened when the target folder was the source folder written differently (with a separator at the end, or with `/` instead of `\` or in another case on Windows), reached through a link or opened over a second connection to the same server, and with `hoplix-cli cp file .`, `get`, `put` and `watch` into the watched folder. Such a copy now stops with *Source and target are the same file*. `hoplix-cli` refuses it before copying, and also a folder copied into itself.
- A transfer that failed or was retried before it started to write no longer takes the old content of an existing target file for a part of the copy. It could finish without an error and leave a damaged file.
- The fixed answer *Resume if smaller* and `hoplix-cli --resume` no longer replace an existing file that is larger than the source or whose size is unknown. Hoplix asks instead, and `hoplix-cli` skips the file with a warning.
- *Verify after transfer* no longer fails for files whose size the folder listing did not show or showed out of date, such as links on an FTP server or a log that grows, and *Retry* no longer fails the same way again. The copy is checked against what was actually copied, Hoplix asks the file itself for a size the listing lacks, and a retry uses the current size, so an upload to WebDAV of a file that grew meanwhile goes through.
- A file or subfolder that cannot be read or written, for example for lack of permission, no longer stops a whole folder transfer, and *Retry* no longer gets stuck on it. Hoplix copies the other entries, then reports the transfer as failed with the entries concerned, and *Retry* tries only those again, also after a restart. `hoplix-cli get -r`, `put -r` and `cp -r` copy the rest as well and then fail naming them.
- Synchronising a folder with a folder inside it, such as `site/public` into `site`, could delete the source when mirroring with deletions, because the outer folder listed the inner one as an extra entry. The app and `hoplix-cli sync` now refuse a folder that is the other one or lies inside it, also over separate connections to the same server.
- Synchronising both ways with a server that cannot keep modification times, such as a WebDAV server other than Nextcloud or ownCloud, copied files back on every run, because the time of the upload counted as a newer change. As in the other directions, a newer time there now only counts when the size differs too, and the dialog points this out.
- The status line of a running synchronisation no longer stays stuck when finished jobs of it are removed from the transfer list: it keeps counting and reports when the synchronisation is done.
- FTP: files and folders whose names start with a dot, such as `.htaccess`, were missing from folder listings on servers like vsftpd. Downloads and backups of such folders were incomplete, synchronising uploaded these files again every time, and deleting such a folder failed. Hoplix now asks for these names too and uses the plain listing on servers that do not understand the request.
- FTP: servers such as ProFTPD and Pure-FTPd mark symbolic links in their machine-readable listings in their own way. Such links were missing from the file list, and their details could not be read. They are now listed, and links to folders open like folders.
- FTP: resuming a download from a server that refuses to continue at a position (`REST`) failed every time. Hoplix now downloads such a file from the start and skips the part that is already there. Resuming an upload on a server that does not allow it, such as ProFTPD with its default settings, now uploads the whole file from the start in the same transfer, and a retry never continues a file on a server that has stopped resuming uploads.
- FTP: a server that stopped answering or stopped sending in the middle of a transfer or folder listing could make Hoplix wait forever. Waiting for the server is now limited by the connection timeout of the site, after which the transfer is retried, and folder listings larger than 64 MiB are refused instead of filling the memory.
- FTP: *Verify after transfer* now also works on servers that offer SHA-1 checksums only under the older command name `XSHA`. Hoplix sent `XSHA1`, which such servers refuse, and quietly fell back to MD5, CRC32 or only the size.
- Pausing or cancelling an upload to WebDAV no longer stores the part sent so far as the whole file when the size of the source is unknown, such as for a linked file on an FTP server. An existing file on the server stays unchanged, and resuming uploads the file again from the start.
- Deleting, renaming and creating a folder always act in the folder in which the dialog was opened. Before, a folder listing that arrived while the dialog was open, or the back button of the mouse, could make them delete or rename an entry with the same name in another folder. While a dialog is open, the back and forward buttons of the mouse no longer change the folder, and Del, F2 and F4 do nothing while a folder is still loading, like the buttons.
- While the results of a search in subfolders are shown, shortcuts, the command palette and the Rename, Delete and Edit buttons no longer act on the entries selected in the folder behind them. Before, Ctrl+A and Del could delete the whole folder instead of the results. The arrow keys, Home and End now move through the results, Enter shows the chosen result in its folder and Ctrl+Shift+C copies its path; Del, F2, F4 and Alt+Enter do nothing there.
- The question about an existing file no longer gets lost when it arrives while another dialog is open: it appears once that dialog is closed. Before, the transfer waited for a decision forever. The question about an unknown server key also waits instead of replacing an open dialog, and a dialog that appears by itself closes open menus and the command palette, so a menu entry can no longer replace it.
- Closing Hoplix no longer deletes edited files with changes that are not uploaded yet without asking, and no longer cuts off their running uploads: it asks first, *Upload and close* uploads the changes and closes once all uploads are finished, *Close without uploading* drops them. Closing a tab asks the same about its edited files.
- Site editor: when the saved passwords were locked with the master password, “Save and connect” dropped newly entered passwords if the site also had saved ones: jump host and proxy passwords were never saved, and a new password for the server only after a successful connection. They are now saved as soon as you unlock.
- Passwords that `hoplix-cli` or a second Hoplix window saved in `secrets.vault` while the app was open were lost as soon as the app saved or removed a password, and a master password changed in one window could be undone by another. Hoplix now reads the file again before every change and keeps the other passwords; if the master password was changed elsewhere, it asks for it again before saving.
- Importing sites while the site list could not be saved, for example because `sites.conf` could not be read at startup or was locked by another program, reported the sites as imported, although they were gone after a restart, and saved their passwords for sites that no longer existed. The message now says why the list was not saved, and the passwords are not saved.
- If `bookmarks.conf` could not be read at startup, bookmarking or editing the bookmarks of a local folder replaced the file with only the new bookmarks. Like the other lists, the file now stays untouched until the next start, and Hoplix says so.
- WebDAV: a file opened as a folder on an Apache server from version 2.4.72 showed *The path does not exist* instead of *This is not a folder*, because Apache answers this request differently since that version.
- A failed connection only showed the server name, such as *The connection failed: example.com*, also when connecting a tab restored after a restart. The message now names the server with its port and the cause: no answer in time, with the hint that a firewall or a server that blocks an address after failed sign-ins can be the reason, a refused connection, an unknown server name or no route through the network. Behind a jump host or proxy, it also says where the connection failed. `hoplix-cli` reports the same.
- Linux: saving, reading or deleting a password in KWallet failed now and then, in about one attempt in 256, with *Client public key size is invalid*. The library for the keyring now always sends its key at full length.

#### Security

- SFTP: a server key of another type than the stored one, for example ECDSA where Ed25519 was trusted, was shown like the key of a server Hoplix had never connected to, and `hoplix-cli` accepted it with `--accept-host-key`. Such a key is now refused as changed. Like OpenSSH, Hoplix also asks a server first for the key types it already knows.
- Site editor: after switching a site between password and key file, directly or by choosing a protocol without key files such as FTP, Hoplix no longer offers to keep the saved secret. Before, it sent the saved key passphrase to the server as password (over FTP in plain text), or tried the saved password as key passphrase. Unless you enter a new one, the saved secret is now removed. The same applies to the jump host. The hint to leave the field empty also disappears when “Save password” is switched off.
- `hoplix-cli keygen --passphrase-env` with a variable that is set but empty, as CI services do for a missing secret, wrote the private key without encryption. It now stops with an error; leave out `--passphrase-env` for a key without passphrase.
- Portable Hoplix: `hoplix-cli sites import` saved the passwords from an encrypted site list in the Windows Credential Manager or the keyring of the computer when there was no file with a master password yet, so they stayed on that computer and the app did not find them. Like the app, it now keeps them in the file protected by the master password and creates it with `--master-password-env`, unless the keyring was chosen for the portable copy.
- Importing a site list from someone else no longer takes over local folders and key files that point to a network share, a device or a parent folder. When connecting, Hoplix opened such paths, so on Windows the sign-in was sent to the server of the share, and a device such as `/dev/zero` kept Hoplix reading forever. Such paths are removed from the imported sites, and the app and `hoplix-cli` say how many.
- The app now shows names from a server or an imported site list without bidirectional formatting characters and with control characters such as ESC as escapes (`\u{1b}`), like `hoplix-cli`: in the file list, tab and window titles, dialogs, search results, the transfer list and history, menus and error messages. Before, a file named `invoice`, U+202E, `fdp.exe` appeared as `invoiceexe.pdf`. Renaming, deleting and copying still use the real name. Where you edit such a name, in the path bar or when renaming, a warning below the field spells out the hidden characters.
- Updated the libraries Hoplix is built from. Among them, *serde_json* 1.0.157 fixes a crash on specially crafted JSON (RUSTSEC-2026-0650); Hoplix reads JSON only in the update check, from GitHub. *p521* 0.14.1 fixes a flaw that could reveal a P-521 private key with a kind of signing Hoplix does not use (RUSTSEC-2026-0662), so SSH keys of this type can stay in use.
- FTPS, WebDAV over HTTPS and the update check now offer the hybrid post-quantum key exchange X25519MLKEM768. With a server that supports it, a recorded connection is protected against being decrypted later with a quantum computer. For this, Hoplix now takes its cryptography from *aws-lc-rs* instead of *ring*, which rustls no longer supports in its next version. Passwords saved with a master password and remembered certificates stay valid.

### Deutsch

#### Geändert

- Die Datenschutzseite nennt jetzt auch die Header `X-OC-MTime` und `Content-Length` bei WebDAV-Uploads, die FTP-Befehle nach der Anmeldung, die anonyme Anmeldung der App und alles, was eine ohne Passwörter exportierte Serverliste enthält.
- Fremdkomponenten aktualisiert: crc32fast 1.5.6, jiff 1.1.1, quick-xml 0.42.0, russh 0.66.1, rustls 0.23.49.

#### Behoben

- Eine Datei auf sich selbst zu kopieren leert sie nicht mehr. Das passierte, wenn der Zielordner der Quellordner in anderer Schreibweise war (mit Trenner am Ende oder unter Windows mit `/` statt `\` oder in anderer Groß- und Kleinschreibung), über eine Verknüpfung erreicht oder über eine zweite Verbindung zum selben Server geöffnet wurde, sowie bei `hoplix-cli cp datei .`, `get`, `put` und `watch` in den beobachteten Ordner. Eine solche Kopie bricht jetzt mit *Quelle und Ziel sind dieselbe Datei* ab. `hoplix-cli` lehnt sie schon vor dem Kopieren ab, ebenso einen Ordner, der in sich selbst kopiert werden soll.
- Eine Übertragung, die fehlschlug oder wiederholt wurde, bevor sie zu schreiben begann, hält den alten Inhalt einer vorhandenen Zieldatei nicht mehr für einen Teil der Kopie. Sie konnte ohne Fehler enden und eine beschädigte Datei hinterlassen.
- Die feste Antwort *Fortsetzen, wenn kleiner* und `hoplix-cli --resume` ersetzen keine vorhandene Datei mehr, die größer als die Quelle ist oder deren Größe unbekannt ist. Hoplix fragt stattdessen nach, `hoplix-cli` überspringt die Datei mit einer Warnung.
- *Nach der Übertragung prüfen* schlägt nicht mehr bei Dateien fehl, deren Größe die Ordnerliste nicht oder veraltet zeigte, etwa Links auf einem FTP-Server oder eine wachsende Logdatei, und *Wiederholen* scheitert nicht mehr auf dieselbe Weise. Die Kopie wird mit dem verglichen, was tatsächlich kopiert wurde, eine in der Liste fehlende Größe fragt Hoplix bei der Datei selbst ab, und ein neuer Versuch nutzt die aktuelle Größe, sodass ein Upload zu WebDAV einer inzwischen gewachsenen Datei durchgeht.
- Eine Datei oder ein Unterordner, die sich nicht lesen oder schreiben lassen, etwa mangels Rechten, halten nicht mehr eine ganze Ordnerübertragung auf, und *Wiederholen* bleibt nicht mehr daran hängen. Hoplix kopiert die übrigen Einträge, meldet die Übertragung danach mit den betroffenen Einträgen als fehlgeschlagen, und *Wiederholen* versucht nur diese noch einmal, auch nach einem Neustart. `hoplix-cli get -r`, `put -r` und `cp -r` kopieren ebenfalls den Rest und schlagen danach mit diesen Einträgen fehl.
- Einen Ordner mit einem Ordner darin zu synchronisieren, etwa `site/public` nach `site`, konnte beim Spiegeln mit Löschen die Quelle löschen, weil der äußere Ordner den inneren als überzähligen Eintrag sah. Die App und `hoplix-cli sync` lehnen jetzt einen Ordner ab, der der andere ist oder in ihm liegt, auch über getrennte Verbindungen zum selben Server.
- Beim Synchronisieren in beide Richtungen mit einem Server, der keine Änderungszeiten übernehmen kann, etwa einem WebDAV-Server außer Nextcloud und ownCloud, wurden Dateien bei jedem Lauf zurückkopiert, weil die Zeit des Uploads als neuere Änderung galt. Wie bei den anderen Richtungen zählt eine neuere Zeit dort jetzt nur, wenn sich auch die Größe unterscheidet, und der Dialog weist darauf hin.
- Die Statuszeile einer laufenden Synchronisation bleibt nicht mehr hängen, wenn fertige Aufträge daraus aus der Übertragungsliste entfernt werden: Sie zählt weiter und meldet, wenn die Synchronisation abgeschlossen ist.
- FTP: Dateien und Ordner, deren Name mit einem Punkt beginnt, etwa `.htaccess`, fehlten auf Servern wie vsftpd in der Ordnerliste. Downloads und Sicherungen solcher Ordner waren unvollständig, das Synchronisieren lud diese Dateien jedes Mal erneut hoch, und das Löschen eines solchen Ordners schlug fehl. Hoplix fragt diese Namen jetzt mit ab und nimmt auf Servern, die die Anfrage nicht verstehen, die einfache Liste.
- FTP: Server wie ProFTPD und Pure-FTPd kennzeichnen symbolische Verknüpfungen in ihren maschinenlesbaren Listen auf eigene Art. Solche Verknüpfungen fehlten in der Dateiliste, und ihre Angaben ließen sich nicht lesen. Sie erscheinen jetzt, und Verknüpfungen zu Ordnern öffnen sich wie Ordner.
- FTP: Das Fortsetzen eines Downloads von einem Server, der das Weitermachen an einer Stelle (`REST`) ablehnt, scheiterte jedes Mal. Hoplix lädt eine solche Datei jetzt von vorn und überspringt den Teil, der schon da ist. Das Fortsetzen eines Uploads auf einem Server, der es nicht erlaubt, etwa ProFTPD in den Standardeinstellungen, lädt die Datei jetzt in derselben Übertragung von vorn hoch, und ein neuer Versuch setzt eine Datei nie auf einem Server fort, der das Fortsetzen von Uploads nicht mehr anbietet.
- FTP: Ein Server, der mitten in einer Übertragung oder Ordnerliste nicht mehr antwortete oder keine Daten mehr schickte, konnte Hoplix endlos warten lassen. Das Warten auf den Server ist jetzt durch den Verbindungs-Timeout des Servers begrenzt, danach wird die Übertragung wiederholt, und Ordnerlisten über 64 MiB werden abgelehnt, statt den Speicher zu füllen.
- FTP: *Nach der Übertragung prüfen* funktioniert jetzt auch auf Servern, die SHA-1-Prüfsummen nur unter dem älteren Befehlsnamen `XSHA` anbieten. Hoplix schickte `XSHA1`, das solche Server ablehnen, und wich unbemerkt auf MD5, CRC32 oder nur die Größe aus.
- Ein angehaltener oder abgebrochener Upload zu WebDAV speichert nicht mehr den bis dahin gesendeten Teil als ganze Datei, wenn die Größe der Quelle unbekannt ist, etwa bei einer verlinkten Datei auf einem FTP-Server. Eine vorhandene Datei auf dem Server bleibt unverändert, und beim Fortsetzen lädt Hoplix die Datei von vorn hoch.
- Löschen, Umbenennen und Neuer Ordner wirken immer in dem Ordner, in dem der Dialog geöffnet wurde. Bisher konnte eine Ordnerliste, die bei offenem Dialog ankam, oder die Zurück-Taste der Maus dazu führen, dass ein gleichnamiger Eintrag in einem anderen Ordner gelöscht oder umbenannt wurde. Bei offenem Dialog wechseln die Zurück- und Vor-Tasten der Maus den Ordner nicht mehr, und Entf, F2 und F4 bewirken wie die Schaltflächen nichts, solange ein Ordner noch lädt.
- Solange die Ergebnisse einer Suche in Unterordnern angezeigt werden, wirken Tastenkürzel, die Befehlspalette und die Schaltflächen Umbenennen, Löschen und Bearbeiten nicht mehr auf die Einträge, die im Ordner dahinter ausgewählt sind. Bisher konnten Strg+A und Entf den ganzen Ordner statt der Treffer löschen. Die Pfeiltasten, Pos1 und Ende bewegen sich jetzt durch die Treffer, Enter zeigt den gewählten Treffer in seinem Ordner und Strg+Umschalt+C kopiert seinen Pfad; Entf, F2, F4 und Alt+Enter bewirken dort nichts.
- Die Rückfrage zu einer vorhandenen Datei geht nicht mehr verloren, wenn sie bei offenem Dialog eintrifft: Sie erscheint, sobald dieser Dialog geschlossen ist. Bisher wartete die Übertragung dann für immer auf eine Entscheidung. Auch die Frage nach einem unbekannten Serverschlüssel wartet, statt einen offenen Dialog zu ersetzen, und ein Dialog, der von selbst erscheint, schließt offene Menüs und die Befehlspalette, sodass ein Menüeintrag ihn nicht mehr ersetzen kann.
- Beim Beenden löscht Hoplix bearbeitete Dateien mit noch nicht hochgeladenen Änderungen nicht mehr ohne Rückfrage und bricht ihre laufenden Uploads nicht mehr ab: Es fragt zuerst nach, *Hochladen und schließen* lädt die Änderungen hoch und schließt, sobald alle Uploads fertig sind, *Ohne Hochladen schließen* verwirft sie. Beim Schließen eines Tabs fragt Hoplix ebenso nach seinen bearbeiteten Dateien.
- Server-Editor: Waren die gespeicherten Passwörter mit dem Master-Passwort gesperrt, verwarf „Speichern und verbinden“ neu eingegebene Passwörter, wenn der Server auch gespeicherte hatte: Passwörter für Jump-Host und Proxy wurden nie gespeichert, ein neues Passwort für den Server erst nach einer erfolgreichen Verbindung. Sie werden jetzt gleich beim Entsperren gespeichert.
- Passwörter, die `hoplix-cli` oder ein zweites Hoplix-Fenster in `secrets.vault` gespeichert hatte, während die App offen war, gingen verloren, sobald die App ein Passwort speicherte oder entfernte, und ein in einem Fenster geändertes Master-Passwort konnte ein anderes Fenster rückgängig machen. Hoplix liest die Datei jetzt vor jeder Änderung neu ein und behält die übrigen Passwörter; wurde das Master-Passwort anderswo geändert, fragt Hoplix vor dem Speichern erneut danach.
- Ein Import von Servern, während die Serverliste nicht gespeichert werden konnte, etwa weil `sites.conf` beim Start nicht lesbar war oder von einem anderen Programm gesperrt war, meldete die Server als importiert, obwohl sie nach einem Neustart fehlten, und speicherte ihre Passwörter für Server, die es dann nicht mehr gab. Die Meldung sagt jetzt, warum die Liste nicht gespeichert wurde, und die Passwörter werden nicht gespeichert.
- Konnte `bookmarks.conf` beim Start nicht gelesen werden, ersetzte ein neues oder bearbeitetes Lesezeichen eines lokalen Ordners die Datei durch die neuen Lesezeichen. Wie die anderen Listen bleibt die Datei jetzt bis zum nächsten Start unverändert, und Hoplix weist darauf hin.
- WebDAV: Eine als Ordner geöffnete Datei auf einem Apache-Server ab Version 2.4.72 zeigte *Der Pfad existiert nicht* statt *Das ist kein Ordner*, weil Apache diese Anfrage seit dieser Version anders beantwortet.
- Eine fehlgeschlagene Verbindung zeigte nur den Servernamen, etwa *Die Verbindung ist fehlgeschlagen: example.com*, auch beim Verbinden eines nach einem Neustart wiederhergestellten Tabs. Die Meldung nennt jetzt den Server mit Port und den Grund: keine rechtzeitige Antwort, mit dem Hinweis, dass eine Firewall oder ein Server, der eine Adresse nach fehlgeschlagenen Anmeldungen sperrt, die Ursache sein kann, eine abgelehnte Verbindung, ein unbekannter Servername oder kein Weg durch das Netzwerk. Hinter einem Jump-Host oder Proxy sagt sie auch, wo die Verbindung scheiterte. `hoplix-cli` meldet dasselbe.
- Linux: Das Speichern, Lesen oder Löschen eines Passworts in KWallet schlug gelegentlich fehl, etwa bei jedem 256. Versuch, mit *Client public key size is invalid*. Die Bibliothek für den Schlüsselbund sendet ihren Schlüssel jetzt immer in voller Länge.

#### Sicherheit

- SFTP: Ein Serverschlüssel eines anderen Typs als der gespeicherte, zum Beispiel ECDSA, wo Ed25519 vertraut war, wurde wie der Schlüssel eines Servers angezeigt, mit dem Hoplix noch nie verbunden war, und `hoplix-cli` übernahm ihn mit `--accept-host-key`. Ein solcher Schlüssel wird jetzt als geändert abgelehnt. Wie OpenSSH fragt Hoplix einen Server außerdem zuerst nach den Schlüsseltypen, die es schon kennt.
- Server-Editor: Wenn ein Server zwischen Passwort und Schlüsseldatei wechselt, direkt oder über ein Protokoll ohne Schlüsseldateien wie FTP, bietet Hoplix nicht mehr an, das gespeicherte Geheimnis zu behalten. Bisher schickte es die gespeicherte Passphrase des Schlüssels als Passwort an den Server (bei FTP im Klartext) oder probierte das gespeicherte Passwort als Passphrase. Ohne neue Eingabe wird das gespeicherte Geheimnis jetzt entfernt. Für den Jump-Host gilt dasselbe. Der Hinweis, das Feld leer zu lassen, verschwindet auch, wenn „Passwort speichern“ ausgeschaltet wird.
- `hoplix-cli keygen --passphrase-env` mit einer gesetzten, aber leeren Variable, wie sie CI-Dienste bei einem fehlenden Secret liefern, schrieb den privaten Schlüssel unverschlüsselt. Jetzt bricht der Befehl mit einem Fehler ab; für einen Schlüssel ohne Passphrase `--passphrase-env` weglassen.
- Portables Hoplix: `hoplix-cli sites import` speicherte die Passwörter aus einer verschlüsselten Serverliste in der Windows-Anmeldeinformationsverwaltung bzw. im Schlüsselbund des Computers, solange es noch keine Datei mit Master-Passwort gab. Sie blieben so auf diesem Computer, und die App fand sie nicht. Wie die App legt das Werkzeug sie jetzt in der mit dem Master-Passwort geschützten Datei ab und erstellt sie mit `--master-password-env`, außer für die portable Kopie wurde der Schlüsselbund gewählt.
- Der Import einer Serverliste von jemand anderem übernimmt keine lokalen Ordner und Schlüsseldateien mehr, die auf eine Netzwerkfreigabe, ein Gerät oder einen übergeordneten Ordner zeigen. Beim Verbinden öffnete Hoplix solche Pfade, unter Windows ging so die Anmeldung an den Server der Freigabe, und ein Gerät wie `/dev/zero` ließ Hoplix endlos lesen. Solche Pfade werden aus den importierten Servern entfernt, und App und `hoplix-cli` nennen ihre Anzahl.
- Die App zeigt Namen von einem Server oder aus einer importierten Serverliste jetzt ohne Zeichen zur Steuerung der Schreibrichtung und mit Steuerzeichen wie ESC als Escape (`\u{1b}`) an, wie `hoplix-cli`: in der Dateiliste, in Tab- und Fenstertiteln, Dialogen, Suchergebnissen, Übertragungsliste und Verlauf, Menüs und Fehlermeldungen. Bisher erschien eine Datei namens `invoice`, U+202E, `fdp.exe` als `invoiceexe.pdf`. Umbenennen, Löschen und Kopieren nutzen weiter den echten Namen. Wo man einen solchen Namen bearbeitet, in der Pfadleiste oder beim Umbenennen, schreibt ein Hinweis unter dem Feld die versteckten Zeichen aus.
- Die Bibliotheken, aus denen Hoplix gebaut wird, sind aktualisiert. Darunter behebt *serde_json* 1.0.157 einen Absturz bei präpariertem JSON (RUSTSEC-2026-0650); Hoplix liest JSON nur bei der Update-Prüfung von GitHub. *p521* 0.14.1 behebt eine Lücke, durch die ein privater P-521-Schlüssel bei einer Art des Signierens preisgegeben werden konnte, die Hoplix nicht nutzt (RUSTSEC-2026-0662); SSH-Schlüssel dieses Typs können also weiter verwendet werden.
- FTPS, WebDAV über HTTPS und die Update-Prüfung bieten jetzt den hybriden Post-Quanten-Schlüsselaustausch X25519MLKEM768 an. Mit einem Server, der ihn unterstützt, ist eine mitgeschnittene Verbindung davor geschützt, später mit einem Quantencomputer entschlüsselt zu werden. Dafür nimmt Hoplix seine Kryptografie jetzt aus *aws-lc-rs* statt aus *ring*, das rustls in seiner nächsten Version nicht mehr unterstützt. Mit dem Master-Passwort gespeicherte Passwörter und gemerkte Zertifikate bleiben gültig.

## [0.8.0] - 2026-12-07

### English

#### Added

- A hint appears when a new master password or the password for an exported site list is shorter than 12 characters. Such a password is easy to crack once the file is out of your hands (exported lists are meant to be passed on, and portable Hoplix keeps saved passwords next to the program). It can still be used.

#### Changed

- A click next to a dialog no longer cancels dialogs where that has consequences beyond the dialog: the question about an existing file (it stopped the whole transfer), an unknown server key, questions from the server, renaming several files and dialogs that are still working. They close with their buttons or Esc; other dialogs still close with a click next to them.
- The Linux packages recommend the CA certificates of the system (`ca-certificates`).
- Comparing and synchronising large folders is faster: the sync dialog stays responsive with many files, and transfers of many small files take less work to show their progress.
- The transfer history stays smooth with thousands of entries: like the file list, it only builds the rows in view.
- On Windows, `hoplix.exe` and `hoplix-cli.exe` no longer need the Visual C++ Redistributable, because the C runtime is now built in.
- `hoplix-cli sync` with many thousand files spends less time keeping track of the finished files.
- SSH: when Hoplix asks for a password because none is saved or entered, a mistyped password can now be entered again, up to three times like with OpenSSH. Before, on servers that only accept passwords, the first typo ended the sign-in. Saved passwords are still sent only once.
- `hoplix-cli watch`: the summary when it stops also counts the files it skipped because the server has them under a name that differs only in upper and lower case. `hoplix-cli help` and the command line documentation now describe this skipping for `get`, `put`, `cp`, `sync` and `watch`.
- FTP: when a server refuses a file for lack of space, the error message now also shows the server's reply, so you can tell a full disk from an exceeded quota.
- Replacing many existing files needs fewer requests: the check for another spelling asks a server that tells upper and lower case apart once per folder instead of once per file, and stays fast in folders with many thousand files. Batch renaming only in upper and lower case on a server that ignores case lists the folder once instead of once per file.
- Copying many files into an open folder puts less load on the connection: the folder is listed again at most once more while a listing is still running, instead of once for every finished file, and a running comparison with that folder no longer starts over after every file.
- Batch renaming: the preview keeps up with typing when the search text starts with `*`, such as `* (1)`. With many thousand files the window no longer stalls on every key press.
- SFTP: uploading folders needs one request less for each new folder, which is noticeably faster for many folders over a slow connection.
- FTP and FTPS: uploading into folders that already exist needs one request less for each folder, which is noticeably faster when uploading a website again over a slow connection.

#### Removed

- SCP is no longer offered, in the app and in `hoplix-cli`. It was rarely used, needs a POSIX shell and GNU `ls` on the server and cannot resume transfers; OpenSSH itself copies over SFTP since version 9.0. Sites, recent connections and unfinished transfers saved with SCP now connect over SFTP with the same sign-in, jump host and proxy. `hoplix-cli` refuses `scp://` addresses and points to `sftp://`.
- S3 is no longer offered, in the app and in `hoplix-cli`. It was rarely used and was the largest and most error-prone connection type; S3 storage is usually managed with the provider's tools or rclone. Saved S3 sites are hidden but stay unchanged in `sites.conf` together with their saved passwords, and a notice says how many there are. Recent S3 connections and unfinished S3 transfers are dropped, and S3 sites in imported site lists are skipped with a notice. `hoplix-cli` refuses `s3://` addresses and the S3 options such as `--endpoint`.

#### Fixed

- Linux: without the CA certificates of the system, connections over TLS (FTPS, WebDAV over HTTPS) failed even for certificates you had trusted. Trusted and remembered certificates now work there too; other certificates are shown for confirmation as unknown.
- The `.rpm` marks the license texts as licenses, so they stay installed on systems that skip documentation.
- If the saved sites, bookmarks, recent connections, transfer history or unfinished transfers could not be read at startup, for example because another program locked the file, Hoplix replaced them with an empty list on the next save, and unlocking the saved passwords with the master password deleted those of all sites. Hoplix now leaves such a file untouched until the next start and says so.
- Sites added with `hoplix-cli` while the app is open are no longer lost when the app saves its sites, and their passwords saved in `secrets.vault` are kept.
- If changing the master password failed while saving, `secrets.vault` could afterwards be saved with the new password although the change was reported as failed. The old password now stays valid.
- Settings, sites, bookmarks, saved passwords and the other lists Hoplix keeps are written to disk completely before they replace the previous version, so a power failure or crash right after saving no longer leaves an empty or partly written file.
- Values that start or end with spaces, such as passwords in exported site lists, local folders of sites or paths of unfinished transfers, are now saved exactly. Before, these spaces were lost when the file was read again.
- WebDAV: names that contain a backslash, such as `a\b.txt`, were shown shortened to the part after the backslash, and actions on such an entry could hit another file. They are now shown and used in full.
- Filtered file lists alternate their row colours again; before, hidden entries could leave two rows of the same colour next to each other.
- Switching off “Include subfolders” in a comparison could be overwritten by the result of the recursive comparison that was still running.
- After a folder is refreshed, the keyboard cursor stays on the same file instead of the same row number.
- Hoplix remembers the normal size and position of the window, even when it is closed maximised or after it was minimised.
- Properties: calculating the folder size stops when the changes are applied, and no longer stays at “Calculating…” when the tab is gone.
- The Tab key keeps the focus inside an open dialog instead of moving it to the fields behind it.
- Signing in with a passphrase-protected SSH key no longer holds up other connections and transfers while the key is decrypted.
- Windows and macOS, and over SFTP on servers that ignore case: renaming a file or folder only in upper and lower case (`a.txt` to `A.txt`) no longer fails with “already exists”.
- Changing permissions of a folder and everything in it no longer stops when the new permissions take away the right to list a folder; folders now change after their contents.
- Windows: editor commands such as `code --wait %1`, the example in the settings, did not start, because programs like Visual Studio Code are started through a `.cmd` file. Hoplix now finds such names in `PATH` with the extensions of `PATHEXT`, like the command prompt.
- If `settings.conf` could not be read at startup, Hoplix started with the default settings and overwrote the file with them on the next change. Like the other lists, the file is now left untouched until the next start, and Hoplix says so.
- The editor field in the settings no longer writes `settings.conf` on every key press; the value is saved with Enter, when you leave the settings or when Hoplix closes.
- Saving the settings no longer removes an unrelated message such as a failed transfer list, and dropping several files no longer replaces the message about the first file with the result of the next.
- Windows: with *Follow system*, Hoplix chose its language from the regional format (dates and numbers) instead of the display language, so an English Windows with German formats showed Hoplix in German. It now follows the display languages in their order of preference.
- `hoplix-cli`: `--key` together with `--password-env` is now rejected like the other combinations of sign-in options; before, the password was silently ignored.
- `hoplix-cli watch` on Linux and macOS: after a sign-in question had been asked on the terminal, Ctrl+C ended the command at once with exit code 130, without the summary and without closing the connection.
- `hoplix-cli sites import`: if a password could not be saved, the import stopped halfway and the remaining passwords were missing. Now all passwords are tried and the command reports how many could not be saved.
- Exporting the transfer history no longer leaves a cut-off file behind when writing fails.
- Comparing and synchronising folders no longer stops when a subfolder cannot be read for lack of permission. The folder is marked “folder cannot be read”, left alone by the synchronisation (nothing in it is copied or deleted) and listed as skipped; `hoplix-cli compare` shows it as `unreadable`, `hoplix-cli sync` reports it, and both end with exit code 1 (`sync --dry-run` only lists it in its plan and ends with exit code 0).
- `hoplix-cli watch`: stopping with Ctrl+C while uploads were still running ended silently as if everything had been uploaded. The unfinished files are now listed, and the command ends with an error.
- `hoplix-cli` without `--key`, `--agent` or `--password-env`: SSH servers that only accept passwords (no keyboard-interactive sign-in) got an empty password and refused the connection. The command now asks for the password on the terminal.
- Changing a transfer setting no longer rewrites the whole transfer history, and the download and upload limits are no longer saved on every key press, but with Enter, when you leave the settings or when Hoplix closes.
- Files dropped onto Hoplix from outside are now restored with the other unfinished transfers after a restart.
- Keep server folder up to date: an upload you cancel in the queue is no longer counted as failed and no longer reported with the English error “cancelled”.
- If generating an SSH key with a passphrase failed, for example because the folder could not be written, the passphrase fields were emptied, so a second click created a key without a passphrase. The passphrase now stays until the key exists.
- Starting a connection while another one was still being established, for example with a double click on a site, mixed up both: the tab, the recent connections and saved passwords could belong to the wrong site. Hoplix now finishes the running connection first, and the choices in the connect form no longer change while connecting.
- Properties: “Apply” no longer stays busy when the tab of the file is gone.
- `hoplix-cli watch` kept every finished upload in memory, so a watch running for days used more and more memory and got slower with each upload.
- `hoplix-cli`: an IPv6 address without square brackets (for example `sftp://demo@fe80::1/`) was silently split at its last colon and led to a confusing connection error on a wrong port. It is now rejected with a hint to write it as `[fe80::1]:port`.
- Opening a dialog or the command palette no longer resets the main window: the scroll position of file lists, search results, history and settings and the cursor in input fields stay as they were.
- Linux and macOS: deleting a link to a folder, or a folder that contains one, failed with “not a folder”. Windows: a link to a folder whose target was gone could not be deleted. The link is now removed and its target left alone.
- A full disk or an exceeded quota now shows “there is not enough space” instead of a general error, and the transfer is no longer retried in vain.
- If the transfer history or the list of unfinished transfers contained bytes that are not valid UTF-8, Hoplix replaced them and saved the changed paths back, so resuming could miss the file. Like the other lists, such a file is now left untouched, and Hoplix says so.
- Batch renaming: planning names that shift into each other, such as numbering 1,000 files one higher, took several seconds and froze the window while typing; it now takes about a millisecond.
- While a connection was still being established, a recent connection chosen from the command palette, *Save and connect* on the sites page or *Connect* on a waiting transfer replaced its details, so it could open with the wrong server's details or a second connection started. These are now ignored until the running connection is finished; the palette offers them again then.
- Batch renaming: changing only upper and lower case (`a.txt` to `A.txt`) in a server folder failed with “already exists” on servers that ignore case, such as OpenSSH on Windows.
- WebDAV: if the connection broke off during an upload while the file was still being read, the error only said “broken pipe” instead of naming the connection error, and an internal error message was written to the console.
- `hoplix-cli copy-id` accepted a `site://` target of an FTP or WebDAV server and wrote `~/.ssh/authorized_keys` over that connection. Like the app, it now adds keys only over SFTP and refuses other sites before connecting.
- FTP and FTPS on servers that ignore case, such as IIS or FileZilla Server: renaming a file or folder only in upper and lower case (`a.txt` to `A.txt`) no longer fails with “already exists”.
- If deleting several entries failed partway, those already deleted stayed in the file list, and comparing or synchronising the folder did nothing until it was refreshed. The list is now refreshed and the error is shown in the status bar. The same applies when creating or renaming fails.
- Properties: if the dialog was closed while permissions were still being changed, the late result could close or show its error in a properties dialog opened afterwards, also for the same file.
- `hoplix-cli watch` checks the local folder before connecting. With a typo in the local path, it no longer asks for a password, code or server key first and only then reports that it is not a folder.
- FTP and FTPS: when the server is full or the quota is used up (replies 452 and 552), Hoplix now says that there is not enough space instead of showing a general error, and no longer retries the upload in vain.
- Synchronising with “Mirror” and deleting extra files: a link to a folder in the target is now removed as a link, without touching the folder it points to. On Linux and macOS the synchronisation stopped with an error, and over SFTP the link stayed and showed up again in every comparison.
- Synchronising: names that differ only in upper and lower case, such as `Report.txt` and `report.txt`, are now copied one after another and no longer overwrite each other unasked. Where the target ignores case, such as Windows, both were copied at the same time into the same file, so its content could be lost; now the usual “File already exists” question appears and also names the existing spelling. Where the target tells them apart, both are copied as before. The command line skips such a file with a warning instead.
- If moving the saved passwords into a newly created `secrets.vault` failed, for example because the disk was full, the half-filled file stayed behind: Hoplix then asked to unlock instead of create it and used it after the next start, although the passwords were still in the system keyring. The new file is now removed again.
- Copying, uploading and downloading folders and files, `hoplix-cli get`, `put` and `cp` and watching a folder no longer replace a file whose name differs only in upper and lower case, such as `Notes.txt` for `notes.txt`. Where the target ignores case, such as Windows, the copy silently wrote into that other file, also when “Overwrite” was chosen for existing files, for example with `Report.txt` and `report.txt` in one folder or after renaming a file to another spelling. Now the “File already exists” question appears and names the existing spelling; the command line skips such a file with a warning, or with `--keep-both` copies it under a new name such as `notes (1).txt`. Files with exactly the same name are replaced as before.
- `hoplix-cli`: `--resume`, `--skip-existing` and `--keep-both` were silently ignored by `sync`, `watch` and the other commands, so `sync` and `watch` overwrote files you meant to keep. They now stop with an error outside `get`, `put` and `cp`.
- The “File already exists” question for a name that differs only in upper and lower case has its own “Do this for all further upper and lower case conflicts in this transfer”: copying `Photos` onto an existing `photos` folder on Windows asks once instead of once per file. The answer holds for the rest of that transfer or synchronisation only. “Do this for all further conflicts” no longer decides such questions that are already waiting, and the question no longer offers “Resume”, which would have appended to the other file. Watching a folder also checks the spelling of the folders before replacing a file.
- Upper and lower case: an answer for all to *Resume*, given for a file of the same name, no longer replaces a later file of the same transfer whose name differs only in case; Hoplix asks instead. On targets that tell apart only the case of letters without accents, such as some USB sticks and NAS shares, a file like `café.txt` no longer stops the check for the other files of its folder, so `photo.jpg` no longer silently replaces `Photo.jpg`. In the question about a name that differs only in case, Enter and the highlighted button now skip the file instead of overwriting it.
- Upper and lower case: an answer for all to *Resume* also no longer replaces a file whose question was still waiting at the same time and whose name differs only in case, for example when synchronising several such names. Hoplix asks about it on its own.
- `hoplix-cli`: `--passphrase-env` was ignored for a saved site that signs in with a key file, so the saved passphrase was used and, without one, the command failed outside a terminal. It now replaces the saved passphrase. Without `--key`, `--passphrase-env` is refused unless the command is `keygen` or uses such a site, instead of being silently ignored. `--agent` with an FTP or WebDAV site now stops with the same message as for an address.
- Adding quotes around the key file of a loaded site, as when pasting a path copied with “Copy as path”, no longer detaches the connection form from the site and no longer switches off saving the password.
- FTP: when a server stopped answering, for example after a change of network, the connection could hang for many minutes and hold up every further action on it. Hoplix now gives up on the unanswered check after the connection timeout and connects again.
- A path in quotes pasted into the path field above the file list, such as one from “Copy as path” in Windows Explorer, now opens the folder instead of showing an error.
- FTP and FTPS: after stopping a search or the counting of a folder size, the tab could report errors such as “/: 250 ok”, and the result of one action could be taken for the next, for example a deletion reported as done. The same could happen when a server answered a check too late. Hoplix now connects again after an interrupted command.
- `hoplix-cli` now also shows control characters such as ESC only as escapes (`\u{1b}`), and leaves out bidirectional formatting characters, in the names of jump hosts, proxies and servers in error messages and sign-in questions, in the names and groups of saved sites in error messages, and in the file names that `watch` reports. Before, a crafted name in an imported site list or a file in a watched folder could still rewrite output in the terminal, change the window title or, in some terminals, fill the clipboard.
- A password saved with a new site is no longer lost when the first master password is set afterwards, as in portable Hoplix. Before, the site was saved without its password, and connecting asked for it again.

#### Security

- WebDAV over HTTP (`dav://`): after signing in with Digest, Hoplix switched to Basic when an answer asked for it, so a forged answer on the way could get the password in plain text. Without TLS it now stays with Digest.
- Questions and farewell messages from SSH servers no longer keep characters that change the writing direction, so a server cannot make a question look like a different one.
- Switching off the automatic update check in the first seconds after start now also stops the check that was about to run; before, the request was still sent and its result saved and shown.
- Linux: settings, sites, bookmarks, recent connections, the transfer lists, the encrypted `secrets.vault` and exported site lists are now saved readable only by your user account.
- Importing an encrypted site list that asks for an extreme number of key derivation rounds is now refused with a message instead of blocking Hoplix for hours.
- Windows: files from a server that you open or edit are now marked as downloaded from the internet, like browsers do. Windows warns before running programs and scripts among them, and Office opens such documents in Protected View.
- On Windows, `hoplix.exe` and `hoplix-cli.exe` load the system DLLs they link against only from the Windows system folder, so a DLL with the same name placed next to the program (e.g. in the downloads folder) is no longer loaded.
- FTPS with implicit TLS through a proxy no longer passes the connection through a temporary port on `127.0.0.1`, which another program on the same computer could have taken over.
- Updates: if `settings.conf` cannot be read, Hoplix no longer asks GitHub for new versions on its own, because the automatic check may be switched off in that file. “Check now” still works. After “Check now” in the first seconds after start, switching off the automatic check now also stops the check that was still waiting.
- Windows: libraries that Hoplix and `hoplix-cli` load while running, such as the Direct3D and Vulkan libraries for drawing the window, now also come only from the Windows system folder, so a DLL with the same name next to the program or in the current folder is not loaded.
- `hoplix-cli` prints file names, paths, owners and error details from a server, and the names and addresses of sites from an imported site list, with control characters such as ESC shown as escapes (`\u{1b}`) and without bidirectional formatting characters. Before, a crafted name on a server or in a site list could rewrite or hide output in the terminal, change the window title or, in some terminals, fill the clipboard.
- WebDAV: a folder listing from a faulty or hostile server can no longer make Hoplix take up several gigabytes of memory. Listings with more than two million XML elements, about 250 000 entries, are refused with an error.
- Several internal hardenings: passwords, passphrases and answers to server questions that dialogs and forms hold are hidden in diagnostic output, so they cannot end up in a log or crash message by mistake. The steps for creating `secrets.vault` that could leave a half-filled file behind can only be used together, and unused functions were removed.

### Deutsch

#### Neu

- Ein Hinweis erscheint, wenn ein neues Master-Passwort oder das Passwort für eine exportierte Site-Liste kürzer als 12 Zeichen ist. Ein solches Passwort lässt sich leicht knacken, sobald die Datei in fremde Hände gerät (exportierte Listen sind zum Weitergeben gedacht, und das portable Hoplix speichert Passwörter neben dem Programm). Verwenden lässt es sich trotzdem.

#### Geändert

- Ein Klick neben einen Dialog bricht keine Dialoge mehr ab, bei denen das Folgen über den Dialog hinaus hat: die Frage zu einer vorhandenen Datei (sie stoppte die ganze Übertragung), ein unbekannter Server-Schlüssel, Fragen des Servers, das Umbenennen mehrerer Dateien und Dialoge, die gerade arbeiten. Sie schließen mit ihren Schaltflächen oder Esc; andere Dialoge schließen weiterhin mit einem Klick daneben.
- Die Linux-Pakete empfehlen die CA-Zertifikate des Systems (`ca-certificates`).
- Vergleichen und Synchronisieren großer Ordner geht schneller: Der Synchronisieren-Dialog bleibt auch bei vielen Dateien flüssig, und Übertragungen vieler kleiner Dateien brauchen weniger Aufwand für die Fortschrittsanzeige.
- Der Übertragungsverlauf bleibt auch mit Tausenden Einträgen flüssig: Wie die Dateiliste baut er nur die sichtbaren Zeilen auf.
- Unter Windows brauchen `hoplix.exe` und `hoplix-cli.exe` das Visual C++ Redistributable nicht mehr, weil die C-Laufzeit jetzt eingebaut ist.
- `hoplix-cli sync` braucht bei vielen Tausend Dateien weniger Zeit, um die fertigen Dateien mitzuzählen.
- SSH: Fragt Hoplix nach einem Passwort, weil keines gespeichert oder eingegeben ist, lässt sich ein vertipptes Passwort jetzt wie bei OpenSSH bis zu dreimal neu eingeben. Bisher beendete auf Servern, die nur Passwörter annehmen, der erste Tippfehler die Anmeldung. Gespeicherte Passwörter werden weiterhin nur einmal gesendet.
- `hoplix-cli watch`: Die Zusammenfassung beim Beenden zählt auch die Dateien, die übersprungen wurden, weil der Server sie unter einem Namen hat, der sich nur in Groß- und Kleinschreibung unterscheidet. `hoplix-cli help` und die Dokumentation der Kommandozeile beschreiben dieses Überspringen jetzt für `get`, `put`, `cp`, `sync` und `watch`.
- FTP: Lehnt ein Server eine Datei wegen fehlenden Platzes ab, zeigt die Fehlermeldung jetzt auch die Antwort des Servers, sodass man eine volle Festplatte von einer überschrittenen Quota unterscheiden kann.
- Das Ersetzen vieler vorhandener Dateien braucht weniger Anfragen: Die Prüfung auf eine andere Schreibweise fragt einen Server, der Groß- und Kleinschreibung unterscheidet, einmal pro Ordner statt einmal pro Datei und bleibt auch in Ordnern mit vielen Tausend Dateien schnell. Mehrere umbenennen nur in Groß- und Kleinschreibung listet auf einem Server, der sie nicht unterscheidet, den Ordner einmal statt einmal pro Datei.
- Das Kopieren vieler Dateien in einen geöffneten Ordner belastet die Verbindung weniger: Läuft noch eine Auflistung, wird der Ordner danach höchstens einmal neu aufgelistet statt nach jeder fertigen Datei, und ein laufender Vergleich mit diesem Ordner beginnt nicht mehr nach jeder Datei von vorn.
- Stapel-Umbenennen: Die Vorschau folgt der Eingabe auch dann flüssig, wenn der Suchtext mit `*` beginnt, etwa `* (1)`. Bei vielen tausend Dateien stockt das Fenster nicht mehr bei jedem Tastendruck.
- SFTP: Beim Hochladen von Ordnern braucht jeder neue Ordner eine Anfrage weniger; bei vielen Ordnern über eine langsame Verbindung ist das spürbar schneller.
- FTP und FTPS: Beim Hochladen in schon vorhandene Ordner braucht jeder Ordner eine Anfrage weniger; das erneute Hochladen einer Website über eine langsame Verbindung ist damit spürbar schneller.

#### Entfernt

- SCP wird nicht mehr angeboten, weder in der App noch in `hoplix-cli`. Es wurde kaum genutzt, braucht auf dem Server eine POSIX-Shell und GNU `ls` und kann Übertragungen nicht fortsetzen; OpenSSH selbst kopiert seit Version 9.0 über SFTP. Mit SCP gespeicherte Server, letzte Verbindungen und unvollständige Übertragungen verbinden sich jetzt über SFTP mit derselben Anmeldung, demselben Jump-Host und Proxy. `hoplix-cli` lehnt `scp://`-Adressen ab und verweist auf `sftp://`.
- S3 wird nicht mehr angeboten, weder in der App noch in `hoplix-cli`. Es wurde kaum genutzt und war die größte und fehleranfälligste Verbindungsart; S3-Speicher wird meist mit den Werkzeugen des Anbieters oder rclone verwaltet. Gespeicherte S3-Server sind ausgeblendet, bleiben aber mit ihren gespeicherten Passwörtern unverändert in `sites.conf`, und ein Hinweis nennt ihre Anzahl. Letzte S3-Verbindungen und unvollständige S3-Übertragungen entfallen, und S3-Server in importierten Serverlisten werden mit einem Hinweis übersprungen. `hoplix-cli` lehnt `s3://`-Adressen und die S3-Optionen wie `--endpoint` ab.

#### Behoben

- Linux: Ohne die CA-Zertifikate des Systems scheiterten Verbindungen über TLS (FTPS, WebDAV über HTTPS) auch bei Zertifikaten, die du bestätigt hattest. Bestätigte und gespeicherte Zertifikate funktionieren dort jetzt auch; andere Zertifikate werden wie unbekannte zur Bestätigung angezeigt.
- Das `.rpm` kennzeichnet die Lizenztexte als Lizenzen, sodass sie auch auf Systemen installiert bleiben, die keine Dokumentation installieren.
- Konnten die gespeicherten Server, Lesezeichen, letzten Verbindungen, der Übertragungsverlauf oder die unfertigen Übertragungen beim Start nicht gelesen werden, etwa weil ein anderes Programm die Datei gesperrt hatte, ersetzte Hoplix sie beim nächsten Speichern durch eine leere Liste, und das Entsperren der gespeicherten Passwörter mit dem Master-Passwort löschte die Passwörter aller Server. Hoplix lässt eine solche Datei jetzt bis zum nächsten Start unverändert und weist darauf hin.
- Server, die mit `hoplix-cli` hinzugefügt werden, während die App geöffnet ist, gehen nicht mehr verloren, wenn die App ihre Server speichert, und ihre in `secrets.vault` gespeicherten Passwörter bleiben erhalten.
- Scheiterte das Ändern des Master-Passworts beim Speichern, konnte `secrets.vault` danach mit dem neuen Passwort gespeichert werden, obwohl die Änderung als gescheitert gemeldet wurde. Das alte Passwort bleibt jetzt gültig.
- Einstellungen, Server, Lesezeichen, gespeicherte Passwörter und die übrigen Listen von Hoplix werden vollständig auf den Datenträger geschrieben, bevor sie die vorherige Fassung ersetzen. Ein Stromausfall oder Absturz direkt nach dem Speichern hinterlässt so keine leere oder halb geschriebene Datei mehr.
- Werte, die mit Leerzeichen beginnen oder enden, etwa Passwörter in exportierten Serverlisten, lokale Ordner von Servern oder Pfade unfertiger Übertragungen, werden jetzt genau gespeichert. Bisher gingen diese Leerzeichen beim erneuten Einlesen verloren.
- WebDAV: Namen mit einem Backslash, etwa `a\b.txt`, wurden auf den Teil nach dem Backslash gekürzt angezeigt, und Aktionen auf einem solchen Eintrag konnten eine andere Datei treffen. Sie werden jetzt vollständig angezeigt und verwendet.
- Gefilterte Dateilisten wechseln ihre Zeilenfarben wieder ab; vorher konnten ausgeblendete Einträge zwei gleichfarbige Zeilen nebeneinander hinterlassen.
- Das Ausschalten von „Unterordner einbeziehen“ in einem Vergleich konnte vom Ergebnis des noch laufenden rekursiven Vergleichs überschrieben werden.
- Nach dem Aktualisieren eines Ordners bleibt der Tastaturcursor auf derselben Datei statt auf derselben Zeilennummer.
- Hoplix merkt sich die normale Größe und Position des Fensters, auch wenn es maximiert geschlossen oder vorher minimiert wurde.
- Eigenschaften: Das Berechnen der Ordnergröße endet, wenn die Änderungen übernommen werden, und bleibt nicht mehr bei „Wird berechnet …“ stehen, wenn der Tab nicht mehr da ist.
- Die Tab-Taste hält den Fokus in einem offenen Dialog, statt ihn auf die Felder dahinter zu setzen.
- Die Anmeldung mit einem SSH-Schlüssel mit Passphrase hält andere Verbindungen und Übertragungen nicht mehr auf, während der Schlüssel entschlüsselt wird.
- Windows und macOS sowie über SFTP auf Servern, die Groß- und Kleinschreibung nicht unterscheiden: Eine Datei oder einen Ordner nur in Groß- und Kleinschreibung umzubenennen (`a.txt` zu `A.txt`) scheitert nicht mehr mit „existiert bereits“.
- Das Ändern der Berechtigungen eines Ordners samt Inhalt bricht nicht mehr ab, wenn die neuen Berechtigungen das Auflisten eines Ordners verbieten; Ordner werden jetzt nach ihrem Inhalt geändert.
- Windows: Editor-Befehle wie `code --wait %1`, das Beispiel in den Einstellungen, starteten nicht, weil Programme wie Visual Studio Code über eine `.cmd`-Datei gestartet werden. Hoplix findet solche Namen jetzt wie die Eingabeaufforderung in `PATH` mit den Endungen aus `PATHEXT`.
- Ließ sich `settings.conf` beim Start nicht lesen, startete Hoplix mit den Standardeinstellungen und überschrieb die Datei bei der nächsten Änderung damit. Wie bei den anderen Listen bleibt die Datei jetzt bis zum nächsten Start unangetastet, und Hoplix sagt das.
- Das Editor-Feld in den Einstellungen schreibt `settings.conf` nicht mehr bei jedem Tastendruck; der Wert wird mit Enter, beim Verlassen der Einstellungen oder beim Schließen von Hoplix gespeichert.
- Das Speichern der Einstellungen entfernt keine fremde Meldung mehr, etwa über eine nicht gespeicherte Übertragungsliste, und beim Ablegen mehrerer Dateien ersetzt das Ergebnis der nächsten Datei nicht mehr die Meldung zur ersten.
- Windows: Mit *Wie im System* wählte Hoplix die Sprache nach dem Regionalformat (Datum und Zahlen) statt nach der Anzeigesprache, sodass ein englisches Windows mit deutschen Formaten Hoplix auf Deutsch zeigte. Jetzt folgt es den Anzeigesprachen in ihrer Reihenfolge.
- `hoplix-cli`: `--key` zusammen mit `--password-env` wird jetzt wie die anderen Kombinationen von Anmeldeoptionen abgelehnt; bisher wurde das Passwort stillschweigend ignoriert.
- `hoplix-cli watch` unter Linux und macOS: Nachdem im Terminal eine Anmeldefrage gestellt worden war, beendete Strg+C den Befehl sofort mit Exit-Code 130, ohne Zusammenfassung und ohne die Verbindung zu schließen.
- `hoplix-cli sites import`: Ließ sich ein Passwort nicht speichern, brach der Import mittendrin ab und die übrigen Passwörter fehlten. Jetzt werden alle Passwörter versucht, und der Befehl meldet, wie viele nicht gespeichert werden konnten.
- Der Export des Übertragungsverlaufs hinterlässt keine abgeschnittene Datei mehr, wenn das Schreiben fehlschlägt.
- Vergleichen und Synchronisieren von Ordnern bricht nicht mehr ab, wenn ein Unterordner mangels Berechtigung nicht lesbar ist. Der Ordner wird als „Ordner nicht lesbar“ markiert, beim Synchronisieren ausgelassen (darin wird nichts kopiert oder gelöscht) und als übersprungen gezählt; `hoplix-cli compare` zeigt ihn als `unreadable`, `hoplix-cli sync` meldet ihn, und beide enden mit Exit-Code 1 (`sync --dry-run` führt ihn nur in seinem Plan auf und endet mit Exit-Code 0).
- `hoplix-cli watch`: Wurde mit Strg+C beendet, während noch Uploads liefen, endete der Befehl ohne Hinweis, als wäre alles hochgeladen. Die nicht fertigen Dateien werden jetzt aufgelistet, und der Befehl endet mit einem Fehler.
- `hoplix-cli` ohne `--key`, `--agent` oder `--password-env`: SSH-Server, die nur Passwörter annehmen (ohne Keyboard-Interactive-Anmeldung), bekamen ein leeres Passwort und lehnten die Verbindung ab. Der Befehl fragt jetzt im Terminal nach dem Passwort.
- Das Ändern einer Übertragungs-Einstellung schreibt nicht mehr den ganzen Übertragungsverlauf neu, und Download- und Upload-Limit werden nicht mehr bei jedem Tastendruck gespeichert, sondern mit Enter, beim Verlassen der Einstellungen oder beim Schließen von Hoplix.
- Von außen auf Hoplix gezogene Dateien werden nach einem Neustart mit den anderen unfertigen Übertragungen wiederhergestellt.
- Server-Ordner aktuell halten: Ein Upload, den du in der Warteschlange abbrichst, zählt nicht mehr als fehlgeschlagen und wird nicht mehr mit dem englischen Fehler „cancelled“ gemeldet.
- Schlug das Erzeugen eines SSH-Schlüssels mit Passphrase fehl, etwa weil der Ordner nicht beschreibbar war, wurden die Passphrase-Felder geleert, und ein zweiter Klick erzeugte einen Schlüssel ohne Passphrase. Die Passphrase bleibt jetzt stehen, bis der Schlüssel erzeugt ist.
- Wurde eine Verbindung gestartet, während eine andere noch aufgebaut wurde, etwa per Doppelklick auf einen Server, vermischte Hoplix beide: Tab, letzte Verbindungen und gespeicherte Passwörter konnten zum falschen Server gehören. Hoplix baut jetzt erst die laufende Verbindung zu Ende auf, und die Auswahllisten im Verbindungsformular ändern sich währenddessen nicht mehr.
- Eigenschaften: „Übernehmen“ bleibt nicht mehr hängen, wenn der Tab der Datei geschlossen wurde.
- `hoplix-cli watch` behielt jeden fertigen Upload im Speicher, sodass ein tagelang laufendes `watch` immer mehr Speicher brauchte und mit jedem Upload langsamer wurde.
- `hoplix-cli`: Eine IPv6-Adresse ohne eckige Klammern (zum Beispiel `sftp://demo@fe80::1/`) wurde still am letzten Doppelpunkt zerlegt und führte zu einem unverständlichen Verbindungsfehler auf einem falschen Port. Sie wird jetzt mit dem Hinweis abgelehnt, sie als `[fe80::1]:port` zu schreiben.
- Ein Dialog oder die Befehlspalette setzt das Hauptfenster nicht mehr zurück: Die Scrollposition von Dateilisten, Suchergebnissen, Verlauf und Einstellungen sowie der Cursor in Eingabefeldern bleiben erhalten.
- Linux und macOS: Das Löschen einer Verknüpfung auf einen Ordner oder eines Ordners, der eine enthält, scheiterte mit „kein Ordner“. Windows: Eine Verknüpfung auf einen nicht mehr vorhandenen Ordner ließ sich nicht löschen. Jetzt wird die Verknüpfung entfernt und ihr Ziel nicht angetastet.
- Bei voller Festplatte oder überschrittenem Kontingent heißt es jetzt „es ist nicht genug Platz frei“ statt eines allgemeinen Fehlers, und die Übertragung wird nicht mehr vergeblich wiederholt.
- Enthielten der Übertragungsverlauf oder die Liste unfertiger Übertragungen Bytes, die kein gültiges UTF-8 sind, ersetzte Hoplix sie und speicherte die veränderten Pfade zurück, sodass das Fortsetzen die Datei verfehlen konnte. Wie bei den anderen Listen bleibt eine solche Datei jetzt unangetastet, und Hoplix sagt das.
- Stapel-Umbenennen: Das Planen von Namen, die ineinander verschoben werden, etwa 1.000 Dateien um eins höher nummerieren, dauerte mehrere Sekunden und blockierte beim Tippen das Fenster; jetzt dauert es etwa eine Millisekunde.
- Während eine Verbindung noch aufgebaut wurde, ersetzten eine zuletzt verwendete Verbindung aus der Befehlspalette, *Speichern und verbinden* auf der Seite der Sites oder *Verbinden* bei einer wartenden Übertragung ihre Angaben, sodass sie mit den Angaben des falschen Servers geöffnet werden konnte oder eine zweite Verbindung startete. Sie werden jetzt ignoriert, bis die laufende Verbindung fertig ist; die Palette bietet sie dann wieder an.
- Stapel-Umbenennen: Nur die Groß- und Kleinschreibung zu ändern (`a.txt` zu `A.txt`), scheiterte in einem Serverordner mit „existiert bereits“, wenn der Server sie nicht unterscheidet, etwa OpenSSH unter Windows.
- WebDAV: Brach die Verbindung während eines Uploads ab, während die Datei noch gelesen wurde, hieß der Fehler nur „broken pipe“ statt den Verbindungsfehler zu nennen, und eine interne Fehlermeldung landete in der Konsole.
- `hoplix-cli copy-id` nahm ein `site://`-Ziel eines FTP- oder WebDAV-Servers an und schrieb `~/.ssh/authorized_keys` über diese Verbindung. Wie die App trägt es Schlüssel jetzt nur noch über SFTP ein und lehnt andere Server vor dem Verbinden ab.
- FTP und FTPS auf Servern, die Groß- und Kleinschreibung nicht unterscheiden, etwa IIS oder FileZilla Server: Eine Datei oder einen Ordner nur in Groß- und Kleinschreibung umzubenennen (`a.txt` zu `A.txt`) scheitert nicht mehr mit „existiert bereits“.
- Schlug das Löschen mehrerer Einträge mittendrin fehl, blieben die schon gelöschten in der Dateiliste stehen, und Vergleichen oder Synchronisieren des Ordners tat nichts, bis er aktualisiert wurde. Die Liste wird jetzt aktualisiert und der Fehler in der Statusleiste angezeigt. Das gilt auch, wenn Anlegen oder Umbenennen fehlschlägt.
- Eigenschaften: Wurde der Dialog geschlossen, während die Rechte noch geändert wurden, konnte das späte Ergebnis einen danach geöffneten Eigenschaften-Dialog schließen oder dort seinen Fehler zeigen, auch bei derselben Datei.
- `hoplix-cli watch` prüft den lokalen Ordner vor dem Verbinden. Bei einem Tippfehler im lokalen Pfad fragt es nicht mehr erst nach Passwort, Code oder Serverschlüssel und meldet erst danach, dass es kein Ordner ist.
- FTP und FTPS: Ist der Server voll oder das Kontingent aufgebraucht (Antworten 452 und 552), meldet Hoplix jetzt, dass nicht genug Platz frei ist, statt eines allgemeinen Fehlers, und wiederholt den Upload nicht mehr vergeblich.
- Synchronisieren mit „Spiegeln“ und Löschen überzähliger Dateien: Eine Verknüpfung auf einen Ordner im Ziel wird jetzt als Verknüpfung entfernt, ohne den Ordner anzutasten, auf den sie zeigt. Unter Linux und macOS brach die Synchronisation mit einem Fehler ab, über SFTP blieb die Verknüpfung stehen und tauchte bei jedem Vergleich wieder auf.
- Synchronisieren: Namen, die sich nur in Groß- und Kleinschreibung unterscheiden, etwa `Report.txt` und `report.txt`, werden jetzt nacheinander kopiert und überschreiben sich nicht mehr ungefragt. Unterscheidet das Ziel die Schreibweise nicht, etwa Windows, wurden beide gleichzeitig in dieselbe Datei kopiert, sodass ihr Inhalt verloren gehen konnte; jetzt erscheint die übliche Frage „Datei existiert bereits“ und nennt auch die vorhandene Schreibweise. Unterscheidet das Ziel sie, werden wie bisher beide kopiert. Die Kommandozeile überspringt eine solche Datei stattdessen mit einer Warnung.
- Scheiterte das Verschieben der gespeicherten Passwörter in eine neu angelegte `secrets.vault`, etwa bei voller Festplatte, blieb die halb gefüllte Datei liegen: Hoplix fragte dann nach dem Entsperren statt nach dem Anlegen und nutzte sie nach dem nächsten Start, obwohl die Passwörter noch im Schlüsselbund des Systems lagen. Die neue Datei wird jetzt wieder entfernt.
- Ordner und Dateien kopieren, hoch- und herunterladen, `hoplix-cli get`, `put` und `cp` und das Beobachten eines Ordners ersetzen keine Datei mehr, deren Name sich nur in Groß- und Kleinschreibung unterscheidet, etwa `Notes.txt` für `notes.txt`. Unterscheidet das Ziel die Schreibweise nicht, etwa Windows, schrieb die Kopie still in diese andere Datei, auch wenn für vorhandene Dateien „Überschreiben“ gewählt war, zum Beispiel bei `Report.txt` und `report.txt` im selben Ordner oder nach dem Umbenennen einer Datei in eine andere Schreibweise. Jetzt erscheint die Frage „Datei existiert bereits“ und nennt die vorhandene Schreibweise; die Kommandozeile überspringt eine solche Datei mit einer Warnung oder kopiert sie mit `--keep-both` unter einem neuen Namen wie `notes (1).txt`. Dateien mit genau gleichem Namen werden wie bisher ersetzt.
- `hoplix-cli`: `--resume`, `--skip-existing` und `--keep-both` wurden von `sync`, `watch` und den übrigen Befehlen still ignoriert, sodass `sync` und `watch` Dateien überschrieben, die erhalten bleiben sollten. Außerhalb von `get`, `put` und `cp` bricht der Befehl jetzt mit einer Fehlermeldung ab.
- Die Frage „Datei existiert bereits“ zu einem Namen, der sich nur in Groß- und Kleinschreibung unterscheidet, hat ein eigenes „Für alle weiteren Konflikte wegen Groß- und Kleinschreibung in dieser Übertragung so verfahren“: Wer `Photos` unter Windows auf einen vorhandenen Ordner `photos` kopiert, wird einmal gefragt statt für jede Datei. Die Antwort gilt nur für den Rest dieser Übertragung oder Synchronisierung. „Für alle weiteren Konflikte so verfahren“ entscheidet solche schon wartenden Fragen nicht mehr mit, und die Frage bietet kein „Fortsetzen“ mehr an, das an die andere Datei angehängt hätte. Auch das Beobachten eines Ordners prüft vor dem Ersetzen einer Datei die Schreibweise der Ordner.
- Groß- und Kleinschreibung: Ein „Fortsetzen“ für alle, das bei einer Datei mit gleichem Namen gewählt wurde, ersetzt keine spätere Datei derselben Übertragung mehr, deren Name sich nur in der Schreibweise unterscheidet; Hoplix fragt stattdessen. Auf Zielen, die die Schreibweise nur bei Buchstaben ohne Akzent gleich behandeln, etwa manchen USB-Sticks und NAS-Freigaben, setzt eine Datei wie `café.txt` die Prüfung für die übrigen Dateien ihres Ordners nicht mehr aus, sodass `photo.jpg` nicht mehr still `Photo.jpg` ersetzt. In der Frage zu einem Namen, der sich nur in der Schreibweise unterscheidet, überspringen Enter und der hervorgehobene Knopf die Datei jetzt, statt sie zu überschreiben.
- Groß- und Kleinschreibung: Ein „Fortsetzen“ für alle ersetzt auch keine Datei mehr, deren Frage zur gleichen Zeit noch wartete und deren Name sich nur in der Schreibweise unterscheidet, etwa beim Synchronisieren mit mehreren solchen Namen. Hoplix fragt für sie einzeln nach.
- `hoplix-cli`: `--passphrase-env` wurde bei einem gespeicherten Server mit Schlüsseldatei ignoriert, sodass die gespeicherte Passphrase genutzt wurde und der Befehl ohne sie außerhalb eines Terminals scheiterte. Jetzt ersetzt die Option die gespeicherte Passphrase. Ohne `--key` lehnt das Werkzeug `--passphrase-env` ab, außer bei `keygen` oder einem solchen Server, statt die Option still zu übergehen. `--agent` mit einem FTP- oder WebDAV-Server bricht jetzt mit derselben Meldung ab wie bei einer Adresse.
- Anführungszeichen um die Schlüsseldatei einer geladenen Site, etwa beim Einfügen eines mit „Als Pfad kopieren“ kopierten Pfads, lösen das Verbindungsformular nicht mehr von der Site und schalten das Speichern des Passworts nicht mehr ab.
- FTP: Antwortete ein Server nicht mehr, etwa nach einem Netzwechsel, konnte die Verbindung viele Minuten hängen und jede weitere Aktion darauf aufhalten. Hoplix bricht die unbeantwortete Prüfung jetzt nach dem Verbindungs-Timeout ab und verbindet sich neu.
- Ein in die Pfadzeile über der Dateiliste eingefügter Pfad in Anführungszeichen, etwa aus „Als Pfad kopieren“ im Windows-Explorer, öffnet jetzt den Ordner, statt einen Fehler zu melden.
- FTP und FTPS: Nach dem Stoppen einer Suche oder der Zählung einer Ordnergröße konnte der Tab Fehler wie „/: 250 ok“ melden, und das Ergebnis einer Aktion konnte der nächsten zugeordnet werden, etwa ein Löschen als erledigt gemeldet. Dasselbe konnte passieren, wenn ein Server eine Prüfung zu spät beantwortete. Hoplix verbindet sich nach einem unterbrochenen Befehl jetzt neu.
- `hoplix-cli` zeigt Steuerzeichen wie ESC jetzt auch in den Namen von Jump-Hosts, Proxys und Servern in Fehlermeldungen und Anmeldeabfragen, in Namen und Gruppen gespeicherter Server in Fehlermeldungen und in den Dateinamen, die `watch` meldet, nur als Escape (`\u{1b}`) und lässt Zeichen zur Steuerung der Schreibrichtung weg. Bisher konnte ein präparierter Name in einer importierten Serverliste oder eine Datei in einem beobachteten Ordner weiterhin Ausgaben im Terminal überschreiben, den Fenstertitel ändern oder in manchen Terminals die Zwischenablage füllen.
- Ein mit einem neuen Server gespeichertes Passwort geht nicht mehr verloren, wenn danach das erste Master-Passwort festgelegt wird, wie im portablen Hoplix. Bisher wurde der Server ohne sein Passwort gespeichert, und beim Verbinden wurde erneut danach gefragt.

#### Sicherheit

- WebDAV über HTTP (`dav://`): Nach einer Anmeldung mit Digest wechselte Hoplix auf Basic, wenn eine Antwort das verlangte; eine unterwegs gefälschte Antwort konnte so das Passwort im Klartext bekommen. Ohne TLS bleibt es jetzt bei Digest.
- Fragen und Abschiedsmeldungen von SSH-Servern behalten keine Zeichen mehr, die die Schreibrichtung ändern, sodass ein Server eine Frage nicht wie eine andere aussehen lassen kann.
- Wird die automatische Update-Prüfung in den ersten Sekunden nach dem Start abgeschaltet, unterbleibt jetzt auch die anstehende Prüfung; bisher ging die Anfrage trotzdem raus, und ihr Ergebnis wurde gespeichert und angezeigt.
- Linux: Einstellungen, Server, Lesezeichen, letzte Verbindungen, die Übertragungslisten, die verschlüsselte `secrets.vault` und exportierte Serverlisten werden jetzt nur für dein Benutzerkonto lesbar gespeichert.
- Der Import einer verschlüsselten Serverliste, die eine extrem hohe Zahl an Runden für die Schlüsselableitung verlangt, wird jetzt mit einem Hinweis abgelehnt, statt Hoplix stundenlang zu blockieren.
- Windows: Dateien von einem Server, die du öffnest oder bearbeitest, werden jetzt wie bei Browsern als aus dem Internet heruntergeladen gekennzeichnet. Windows warnt, bevor darunter Programme und Skripte ausgeführt werden, und Office öffnet solche Dokumente in der geschützten Ansicht.
- Unter Windows laden `hoplix.exe` und `hoplix-cli.exe` die System-DLLs, gegen die sie gelinkt sind, nur noch aus dem Windows-Systemordner; eine gleichnamige DLL neben dem Programm (z. B. im Download-Ordner) wird nicht mehr geladen.
- FTPS mit implizitem TLS über einen Proxy leitet die Verbindung nicht mehr über einen vorübergehenden Port auf `127.0.0.1`, den ein anderes Programm auf demselben Computer hätte übernehmen können.
- Updates: Ist `settings.conf` nicht lesbar, fragt Hoplix nicht mehr von sich aus bei GitHub nach neuen Versionen, denn in der Datei kann die automatische Prüfung abgeschaltet sein. „Jetzt prüfen“ geht weiterhin. Nach „Jetzt prüfen“ in den ersten Sekunden nach dem Start stoppt das Abschalten der automatischen Prüfung jetzt auch die noch wartende Prüfung.
- Windows: Bibliotheken, die Hoplix und `hoplix-cli` erst während der Ausführung laden, etwa die Direct3D- und Vulkan-Bibliotheken zum Zeichnen des Fensters, kommen jetzt ebenfalls nur aus dem Windows-Systemordner; eine gleichnamige DLL neben dem Programm oder im aktuellen Ordner wird nicht geladen.
- `hoplix-cli` gibt Dateinamen, Pfade, Besitzer und Fehlerdetails vom Server sowie Namen und Adressen von Servern aus einer importierten Serverliste mit Steuerzeichen wie ESC als Escape (`\u{1b}`) und ohne Zeichen zur Steuerung der Schreibrichtung aus. Bisher konnte ein präparierter Name auf einem Server oder in einer Serverliste Ausgaben im Terminal überschreiben oder verstecken, den Fenstertitel ändern oder in manchen Terminals die Zwischenablage füllen.
- WebDAV: Eine Ordnerliste von einem fehlerhaften oder feindlichen Server kann Hoplix nicht mehr mehrere Gigabyte Arbeitsspeicher belegen lassen. Listen mit mehr als zwei Millionen XML-Elementen, etwa 250 000 Einträgen, werden mit einem Fehler abgelehnt.
- Mehrere interne Härtungen: Passwörter, Passphrasen und Antworten auf Serverfragen, die Dialoge und Formulare enthalten, sind in Diagnoseausgaben verborgen, sodass sie nicht versehentlich in einem Protokoll oder einer Absturzmeldung landen. Die Schritte zum Anlegen der `secrets.vault`, die eine halb gefüllte Datei hinterlassen konnten, lassen sich nur noch gemeinsam verwenden, und ungenutzte Funktionen wurden entfernt.

## [0.7.5] - 2026-12-04

### English

#### Changed

- Hoplix now reads server data with established, widely used libraries instead of its own code: HTTP for WebDAV, S3 and the update check with *hyper*, XML from S3 and WebDAV servers with *quick-xml*, and the release list of the update check with *serde_json*. Date calculations use *jiff*. MD5 and CRC32 checksums use *md5* and *crc32fast*, Base64 and hex encoding *data-encoding*, and the percent encoding of addresses and paths *percent-encoding*.
- WebDAV: responses that contain entities XML does not define, such as `&nbsp;`, are now refused as invalid, as for S3. Apache and Nextcloud do not send such entities.
- Folders with many files stay smooth: the file list now only builds the rows in view. With 20,000 files, the app reacts to the mouse in under a millisecond instead of about 150 ms.
- The results of a search in subfolders stay smooth as well: with 10,000 results, the app reacts to the mouse in under a millisecond instead of about 70 ms.
- Updated third-party components: windows-sys 0.101.0.

#### Fixed

- Dates that do not exist, such as 30 February, in file lists from servers are no longer turned into a date of the following month.
- WebDAV: files dated before 1970 now show their date, as they already did for S3.
- `THIRD-PARTY-LICENSES.txt` in the Windows packages now also contains the third-party notices that the component *uds_windows* ships.

### Deutsch

#### Geändert

- Hoplix liest Daten von Servern jetzt mit bewährten, weit verbreiteten Bibliotheken statt mit eigenem Code: HTTP für WebDAV, S3 und die Update-Prüfung mit *hyper*, XML von S3- und WebDAV-Servern mit *quick-xml* und die Release-Liste der Update-Prüfung mit *serde_json*. Datumsberechnungen übernimmt *jiff*. MD5- und CRC32-Prüfsummen berechnen *md5* und *crc32fast*, Base64- und Hex-Kodierung übernimmt *data-encoding*, die Prozent-Kodierung von Adressen und Pfaden *percent-encoding*.
- WebDAV: Antworten mit Entitäten, die XML nicht kennt, etwa `&nbsp;`, werden jetzt wie bei S3 als ungültig abgelehnt. Apache und Nextcloud senden solche Entitäten nicht.
- Ordner mit vielen Dateien bleiben flüssig: Die Dateiliste baut jetzt nur die sichtbaren Zeilen auf. Bei 20.000 Dateien reagiert die App in unter einer Millisekunde auf die Maus statt in etwa 150 ms.
- Auch die Ergebnisse einer Suche in Unterordnern bleiben flüssig: Bei 10.000 Treffern reagiert die App in unter einer Millisekunde auf die Maus statt in etwa 70 ms.
- Fremdkomponenten aktualisiert: windows-sys 0.101.0.

#### Behoben

- Nicht existierende Daten wie der 30. Februar in Dateilisten von Servern werden nicht mehr zu einem Datum im Folgemonat.
- WebDAV: Dateien mit einem Datum vor 1970 zeigen jetzt ihr Datum, wie es bei S3 schon der Fall war.
- `THIRD-PARTY-LICENSES.txt` in den Windows-Paketen enthält jetzt auch die Hinweise zu Fremdcode, die die Komponente *uds_windows* mitliefert.

## [0.7.4] - 2026-12-03

### English

#### Added

- SFTP and SCP servers that accept the first password only as a first step and then ask for another one, such as some relay servers, now work: Hoplix asks for the second password in a window (`hoplix-cli` in the terminal) instead of giving up.
- SSH relays: under *Jump host and proxy*, *Type* now offers *SSH relay* next to *SSH jump host* for relay servers that expect a user name such as *relay user,server user@server*. Hoplix builds that name, sends the relay password first and then the server password, and can save the relay password with the site. `hoplix-cli` has `--jump-relay` for the same.

#### Fixed

- When an SSH server or jump host ends the connection during sign-in, Hoplix now shows the server's reason and which server it was, for example the user name format a relay server expects. Before, it showed *Channel send error* or a similar internal message.

### Deutsch

#### Neu

- SFTP- und SCP-Server, die das erste Passwort nur als ersten Schritt annehmen und danach ein weiteres verlangen, zum Beispiel manche Relay-Server, funktionieren jetzt: Hoplix fragt das zweite Passwort in einem Fenster ab (`hoplix-cli` im Terminal), statt aufzugeben.
- SSH-Relays: Unter *Jump-Host und Proxy* bietet *Art* jetzt neben *SSH-Jump-Host* auch *SSH-Relay* für Relay-Server, die einen Benutzernamen wie *Relay-Benutzer,Server-Benutzer@Server* erwarten. Hoplix setzt diesen Namen zusammen, sendet zuerst das Relay-Passwort und danach das Serverpasswort und kann das Relay-Passwort mit dem Server speichern. `hoplix-cli` hat dafür `--jump-relay`.

#### Behoben

- Beendet ein SSH-Server oder Jump-Host die Verbindung während der Anmeldung, zeigt Hoplix jetzt den Grund des Servers und welcher Server es war, zum Beispiel das Format des Benutzernamens, das ein Relay-Server erwartet. Bisher erschien *Channel send error* oder eine ähnliche interne Meldung.

## [0.7.3] - 2026-12-01

### English

#### Changed

- Updated third-party components: suppaftp 13.1.0.

#### Fixed

- WebDAV on Apache: when a path or the base path of a site is a file instead of a folder, Hoplix now says that it is not a folder instead of showing *HTTP 400*.
- *Copy to…* and the context menu no longer offer another tab that shows the current folder over the same connection. For search results, it stays available.
- *Put public key on server…* now asks whether to trust an unknown server key and then continues. Before, you had to connect first, and after *Trust once* the same message appeared again.
- `hoplix-cli`: with `--accept-host-key` or `--remember-host-key`, an unknown SSH server key is now checked and accepted in the same connection before signing in. Before, Hoplix dropped the first connection and connected again, so newer OpenSSH servers could block the computer for a while after several calls.

### Deutsch

#### Geändert

- Fremdkomponenten aktualisiert: suppaftp 13.1.0.

#### Behoben

- WebDAV mit Apache: Ist ein Pfad oder der Basispfad eines Servers eine Datei statt eines Ordners, meldet Hoplix jetzt, dass es kein Ordner ist, statt *HTTP 400* anzuzeigen.
- *Kopieren nach …* und das Kontextmenü bieten keinen anderen Tab mehr an, der über dieselbe Verbindung den aktuellen Ordner zeigt. Für Suchergebnisse bleibt er verfügbar.
- *Öffentlichen Schlüssel auf den Server übertragen …* fragt jetzt bei einem unbekannten Serverschlüssel, ob du ihm vertraust, und macht danach weiter. Bisher musstest du dich zuerst verbinden, und nach *Einmal vertrauen* erschien dieselbe Meldung erneut.
- `hoplix-cli`: Mit `--accept-host-key` oder `--remember-host-key` wird ein unbekannter SSH-Serverschlüssel jetzt vor der Anmeldung in derselben Verbindung geprüft und akzeptiert. Bisher brach Hoplix die erste Verbindung ab und verband sich neu, sodass neuere OpenSSH-Server den Rechner nach mehreren Aufrufen eine Zeit lang sperren konnten.

## [0.7.2] - 2026-11-30

### English

#### Changed

- `hoplix-cli` refuses passwords in addresses (`user:password@host`, also in `--jump`) before connecting. Write a `:` in the user name of a target as `%3A`; in `--jump`, user names with `:` are no longer possible.

#### Security

- Error messages of `hoplix-cli` about addresses, options and environment variables no longer repeat values that may contain a password, for example after `--password=…`, a password in an address or a password given instead of the name of an environment variable. Such passwords could end up in logs, for example of CI jobs.

### Deutsch

#### Geändert

- `hoplix-cli` lehnt Passwörter in Adressen (`user:passwort@host`, auch bei `--jump`) vor dem Verbinden ab. Ein `:` im Benutzernamen eines Ziels wird als `%3A` geschrieben; bei `--jump` sind Benutzernamen mit `:` nicht mehr möglich.

#### Sicherheit

- Fehlermeldungen von `hoplix-cli` zu Adressen, Optionen und Umgebungsvariablen wiederholen keine Werte mehr, die ein Passwort enthalten können, zum Beispiel nach `--password=…`, bei einem Passwort in der Adresse oder wenn statt des Namens einer Umgebungsvariable das Passwort angegeben wurde. Solche Passwörter konnten in Protokollen landen, zum Beispiel von CI-Läufen.

## [0.7.1] - 2026-11-30

### English

#### Changed

- The *Refresh* button above the file list is now a symbol (↻); its tooltip shows the name and the shortcut.

#### Fixed

- Esc now only closes the question about a shortcut that is already in use and no longer leaves the settings.
- Folders that *Keep server folder up to date…* creates or deletes on the server now appear in or disappear from the open file list right away.
- Server tabs that are not connected, for example after a restart, are no longer offered as a copy target. Dragging files from another tab onto one shows a hint instead of starting a transfer that fails.
- Tabs that show the same folder over the same connection are listed only once as a target. Different folders with the same name show their path.

### Deutsch

#### Geändert

- Die Schaltfläche *Aktualisieren* über der Dateiliste ist jetzt ein Symbol (↻); der Tooltip zeigt Namen und Tastenkürzel.

#### Behoben

- Esc schließt jetzt nur noch die Rückfrage zu einem bereits belegten Tastenkürzel und verlässt nicht mehr die Einstellungen.
- Ordner, die die Überwachung auf dem Server anlegt oder löscht, erscheinen bzw. verschwinden jetzt sofort in der geöffneten Dateiliste.
- Nicht verbundene Server-Tabs, zum Beispiel nach einem Neustart, werden nicht mehr als Kopierziel angeboten. Wer Dateien aus einem anderen Tab darauf zieht, bekommt einen Hinweis statt einer fehlgeschlagenen Übertragung.
- Tabs, die über dieselbe Verbindung denselben Ordner zeigen, stehen nur noch einmal als Ziel zur Auswahl. Bei verschiedenen Ordnern mit gleichem Namen steht der Pfad dabei.

## [0.7.0] - 2026-11-29

### English

#### Added

- A right-click in the file list opens a context menu with the actions for the selection (Open, Edit, Preview, copy, download or upload targets, Rename, Delete, Copy path, Properties) or, on empty space, for the current folder; every entry shows its shortcut. The menu key and Shift+F10 open it from the keyboard. Search results and transfers have a context menu too.
- The command palette offers *Edit site: <name>* for every saved site and opens it in the site editor.
- *Keep server folder up to date…* (in the **…** menu of a pane and in the command palette) watches a local folder and uploads new and changed files to a server folder automatically, like WinSCP's *Keep remote directory up to date*. You choose subfolders, the check interval (1 to 60 seconds, default 2), names to ignore (default `*.tmp`, `~$*`, `.git/`), whether deletions are passed on to the server (off by default, with a warning) and whether everything that differs is uploaded first. Files that are still being written are uploaded once they are complete, and folders missing on the server are created first. The status bar shows what is watched, how many files were uploaded, a *Stop* button and any errors; watching stops when the server tab is closed or disconnected.
- `hoplix-cli watch [-r] [--interval <s>] [--delete] [--initial-sync] [--exclude <pattern>] <local> <remote>` does the same on the command line until Ctrl+C and prints one line per upload; it creates the server folder if it is missing, and `--initial-sync` first uploads everything that is new or newer locally.
- Generate SSH keys (Ed25519, optionally with a passphrase) in the site editor and on the connect page, and put the public key on an SFTP or SCP server with one click; `hoplix-cli keygen` and `hoplix-cli copy-id` do the same on the command line.
- Choose an accent colour under *Settings → General → Accent colour*: eight swatches with matching shades for light and dark mode, or your own colour as `#RRGGBB` or with hue, saturation and lightness sliders. Hoplix derives the shades for buttons, selected rows, tabs and menus and always keeps text on the accent colour readable. The colour changes at once without a restart.
- **Settings → Keyboard shortcuts** lets you change, remove, add (up to two per action) and reset keyboard shortcuts, with a search field, a warning when a combination is already taken and *Replace* to move it. Actions without a default shortcut, such as *Settings*, switching the layout or *Keep server folder up to date…*, can get one too. Menus, the command palette and tooltips show the current keys with German modifier names (Strg, Umschalt) in German.
- *Rename multiple…* (Shift+F2, context menu with several entries selected, **…** menu of a pane, command palette) renames many files and folders at once, locally and on servers: build names from a pattern with name, extension, counter, date, time and folder placeholders, find and replace text (with wildcards), and change the case. A live preview shows every new name and blocks renaming while names clash or are invalid; swaps and case-only changes just work. If a rename fails, Hoplix stops, lists what was already renamed and offers *Undo*.
- `hoplix-cli rename <folder> [<pattern>] [--find <text> --replace <text>] [--dry-run]` does the same on the command line.

#### Changed

- Exclude patterns in compare, sync and watch that end in `/`, such as `.git/`, now leave out folders of that name.
- Hoplix is now licensed under the GNU General Public License, version 3 or later, instead of the MIT license. You may still use, change and share it freely; whoever passes on Hoplix or a modified version has to include the source code under the same license. Versions up to 0.6.2 stay available under the MIT license.

#### Fixed

- The status bar no longer keeps an old message on the *Settings*, *Sites* and *Connect* pages or after switching pages, and no longer shows the item count of the file list there. While a synchronisation runs, it shows how many files are done.
- Disabled buttons and menu entries in dark mode are now clearly dimmer than enabled ones.

### Deutsch

#### Neu

- Ein Rechtsklick in die Dateiliste öffnet ein Kontextmenü mit den Aktionen für die Auswahl (Öffnen, Bearbeiten, Vorschau, Kopier-, Download- oder Upload-Ziele, Umbenennen, Löschen, Pfad kopieren, Eigenschaften) oder, auf einer freien Stelle, für den aktuellen Ordner; jeder Eintrag zeigt sein Kürzel. Die Menütaste und Umschalt+F10 öffnen es per Tastatur. Auch Suchergebnisse und Übertragungen haben ein Kontextmenü.
- Die Befehlspalette bietet für jeden gespeicherten Server *Server bearbeiten: <Name>* an und öffnet ihn im Server-Editor.
- *Server-Ordner aktuell halten …* (im Menü **…** eines Bereichs und in der Befehlspalette) beobachtet einen lokalen Ordner und lädt neue und geänderte Dateien automatisch in einen Server-Ordner hoch, wie *Entferntes Verzeichnis aktuell halten* in WinSCP. Du wählst Unterordner, das Prüfintervall (1 bis 60 Sekunden, Standard 2), zu ignorierende Namen (Standard `*.tmp`, `~$*`, `.git/`), ob Löschungen an den Server weitergegeben werden (standardmäßig aus, mit Warnung) und ob zuerst alles hochgeladen wird, was sich unterscheidet. Dateien, die noch geschrieben werden, werden hochgeladen, sobald sie fertig sind, und Ordner, die auf dem Server fehlen, werden vorher angelegt. Die Statusleiste zeigt, was beobachtet wird, wie viele Dateien hochgeladen wurden, eine Schaltfläche *Beenden* und etwaige Fehler; das Beobachten endet, wenn der Server-Tab geschlossen oder die Verbindung getrennt wird.
- `hoplix-cli watch [-r] [--interval <s>] [--delete] [--initial-sync] [--exclude <Muster>] <lokal> <Server>` macht dasselbe auf der Kommandozeile bis Strg+C und gibt pro Upload eine Zeile aus; es legt den Server-Ordner an, wenn er fehlt, und `--initial-sync` lädt zuerst alles hoch, was lokal neu oder neuer ist.
- SSH-Schlüssel (Ed25519, optional mit Passphrase) im Servereditor und auf der Verbindungsseite erzeugen und den öffentlichen Schlüssel mit einem Klick auf einen SFTP- oder SCP-Server übertragen; `hoplix-cli keygen` und `hoplix-cli copy-id` tun dasselbe auf der Kommandozeile.
- Akzentfarbe unter *Einstellungen → Allgemein → Akzentfarbe* wählen: acht Farbfelder mit passenden Tönen für den hellen und dunklen Modus oder eine eigene Farbe als `#RRGGBB` oder mit Reglern für Farbton, Sättigung und Helligkeit. Hoplix leitet die Töne für Schaltflächen, ausgewählte Zeilen, Tabs und Menüs ab und hält Text auf der Akzentfarbe immer lesbar. Die Farbe wechselt sofort, ohne Neustart.
- Unter **Einstellungen → Tastenkürzel** änderst, entfernst, ergänzt (bis zu zwei pro Aktion) und setzt du Tastenkürzel zurück, mit Suchfeld, einem Hinweis, wenn eine Kombination schon vergeben ist, und *Ersetzen*, um sie zu übernehmen. Auch Aktionen ohne Vorgabe-Kürzel, etwa *Einstellungen*, der Wechsel der Ansicht oder *Server-Ordner aktuell halten …*, können eins bekommen. Menüs, Befehlspalette und Tooltips zeigen die aktuellen Tasten, auf Deutsch mit Strg und Umschalt.
- *Mehrere umbenennen …* (Umschalt+F2, Kontextmenü bei mehreren ausgewählten Einträgen, Menü **…** eines Bereichs, Befehlspalette) benennt viele Dateien und Ordner auf einmal um, lokal und auf Servern: Namen aus einem Muster mit Platzhaltern für Name, Endung, Zähler, Datum, Uhrzeit und Ordner bilden, Text suchen und ersetzen (mit Platzhaltern) und die Groß-/Kleinschreibung ändern. Eine Live-Vorschau zeigt jeden neuen Namen und sperrt das Umbenennen, solange Namen doppelt oder ungültig sind; Vertauschungen und reine Änderungen der Schreibung funktionieren einfach. Schlägt ein Umbenennen fehl, hält Hoplix an, listet auf, was schon umbenannt wurde, und bietet *Rückgängig* an.
- `hoplix-cli rename <Ordner> [<Muster>] [--find <Text> --replace <Text>] [--dry-run]` macht dasselbe auf der Kommandozeile.

#### Geändert

- Ausschlussmuster beim Vergleichen, Synchronisieren und Beobachten, die auf `/` enden, wie `.git/`, lassen jetzt Ordner dieses Namens aus.
- Hoplix steht jetzt unter der GNU General Public License, Version 3 oder neuer, statt unter der MIT-Lizenz. Du darfst es weiterhin frei nutzen, verändern und weitergeben; wer Hoplix oder eine veränderte Fassung weitergibt, muss den Quellcode unter derselben Lizenz mitliefern. Versionen bis 0.6.2 bleiben unter der MIT-Lizenz verfügbar.

#### Behoben

- Die Statusleiste behält auf den Seiten *Einstellungen*, *Server* und *Verbinden* und nach einem Seitenwechsel keine alte Meldung mehr und zeigt dort nicht mehr die Anzahl der Einträge der Dateiliste. Während einer Synchronisierung zeigt sie, wie viele Dateien fertig sind.
- Deaktivierte Schaltflächen und Menüeinträge sind im dunklen Modus jetzt deutlich blasser als aktive.

## [0.6.2] - 2026-11-29

### English

#### Added

- *Sign in anonymously* on the *Connect* page and in the site editor for FTP and FTPS: Hoplix hides the user name and password fields, signs in as `anonymous` with the password `anonymous@`, saves no password, shows the sign-in as anonymous in recent connections and copies paths without a user name.
- The site editor has a folder chooser for *Local folder* (*…*): it shows only folders, goes up and into folders, takes a typed path and lists the drives on Windows.
- *Use current folder* fills *Local folder* with the folder of the active local tab and *Remote folder* with the folder of an open tab connected to the site.
- A **▾** next to **Sites** in the top bar lists the saved sites by group and connects with one click, just like a double-click in the site manager, including password prompts. *Manage sites…* opens the site manager. In a narrow window the sites are listed in the **…** menu under *Connect to*.

#### Changed

- Site folders are now called groups (*New group*, *Group*), so they are not mixed up with folders on the server. The *Group* field offers the existing groups and takes a new name, which is created when you save; `/` makes subgroups. Existing site lists keep their folders as groups. `hoplix-cli` accepts `--group`; `--folder` still works.
- Short hints in the site editor explain the group, the folder on the server and the local folder.
- In the modern layout, connecting to a site with a local folder no longer opens another local tab each time: a local tab that already shows the folder is kept, otherwise one opens next to the server tab, and the server tab stays in front.
- The settings page has a list of its sections on the left: a click scrolls to the section, and the section you are looking at is highlighted while you scroll. In narrow windows a section picker at the top replaces the list.
- The top bar no longer shows the app name (the window title does). In a narrow window, the buttons that do not fit move into a **…** menu.
- The bookmarks button is now a compact star (☆/★) with the tooltip “Bookmarks (Ctrl+B)”, leaving more room for the path field. Its menu is as wide as its entries.
- The **Up** button is now an arrow (↑) like Back and Forward; the arrows show their shortcuts as tooltips.
- The transfers summary also counts finished transfers, e.g. “0 running, 0 waiting, 3 done”, with singular forms where the language needs them.
- The file list keeps room for at least five rows: in a low window the transfer list shrinks first (down to two rows) and the transfers header becomes one line, with the “If a file exists” choice and the actions for all transfers in a **…** menu.
- In a narrow pane, actions that do not fit in one row (for example Edit, Preview, Copy to other side, Copy to…) move into a **…** menu of the pane.

#### Fixed

- In a narrow window, the settings page cut off long choices such as the password store; below 720 px each setting now shows its label above the control, which gets the full width.
- In a narrow window, the buttons and the “If a file exists” picker of the transfers panel and the history controls were cut off; they now wrap into further lines.
- In a narrow window, the top bar cut off “Commands”.
- The bookmarks menu cut off its entries because it was only as wide as the button.
- On the Sites page, the site editor was squeezed in a narrow window; the site list now gets narrower and its buttons wrap.
- When a server refuses the anonymous sign-in, the *Connect* page and `hoplix-cli` now say that the server probably does not allow anonymous access and suggest signing in with a user name and password, instead of asking to check the user name, password or key.

### Deutsch

#### Neu

- *Anonym anmelden* auf der Seite *Verbinden* und im Servereditor für FTP und FTPS: Hoplix blendet Benutzername und Passwort aus, meldet sich als `anonymous` mit dem Passwort `anonymous@` an, speichert kein Passwort, zeigt die Anmeldung in den letzten Verbindungen als anonym und kopiert Pfade ohne Benutzernamen.
- Der Servereditor hat eine Ordnerauswahl für *Lokaler Ordner* (*…*): Sie zeigt nur Ordner, geht nach oben und in Ordner hinein, nimmt einen eingetippten Pfad und listet unter Windows die Laufwerke.
- *Aktuellen Ordner übernehmen* füllt *Lokaler Ordner* mit dem Ordner des aktiven lokalen Tabs und *Ordner auf dem Server* mit dem Ordner eines offenen Tabs, der mit dem Server verbunden ist.
- Ein **▾** neben **Server** in der oberen Leiste listet die gespeicherten Server nach Gruppen und verbindet mit einem Klick, genau wie ein Doppelklick in der Serververwaltung, samt Passwortabfragen. *Server verwalten …* öffnet die Serververwaltung. In einem schmalen Fenster stehen die Server im Menü **…** unter *Verbinden mit*.

#### Geändert

- Die Ordner der Serverliste heißen jetzt Gruppen (*Neue Gruppe*, *Gruppe*), damit man sie nicht mit Ordnern auf dem Server verwechselt. Das Feld *Gruppe* bietet die vorhandenen Gruppen an und nimmt einen neuen Namen, der beim Speichern angelegt wird; mit `/` entstehen Untergruppen. Vorhandene Serverlisten behalten ihre Ordner als Gruppen. `hoplix-cli` versteht `--group`; `--folder` funktioniert weiter.
- Kurze Hinweise im Servereditor erklären die Gruppe, den Ordner auf dem Server und den lokalen Ordner.
- In der modernen Ansicht öffnet das Verbinden mit einem Server mit lokalem Ordner nicht mehr jedes Mal einen weiteren lokalen Tab: Ein lokaler Tab, der den Ordner schon zeigt, bleibt, sonst öffnet sich einer neben dem Server-Tab, und der Server-Tab bleibt vorn.
- Die Einstellungsseite hat links eine Liste ihrer Abschnitte: Ein Klick scrollt zum Abschnitt, und beim Scrollen ist der Abschnitt hervorgehoben, den du gerade siehst. In schmalen Fenstern ersetzt eine Abschnittsauswahl oben die Liste.
- Die obere Leiste zeigt den Programmnamen nicht mehr (er steht im Fenstertitel). In einem schmalen Fenster wandern die Schaltflächen, die nicht mehr passen, in ein **…**-Menü.
- Die Lesezeichen-Schaltfläche ist jetzt ein kompakter Stern (☆/★) mit dem Tooltip „Lesezeichen (Strg+B)“, damit das Pfadfeld mehr Platz hat. Ihr Menü ist so breit wie seine Einträge.
- **Nach oben** ist jetzt ein Pfeil (↑) wie Zurück und Vorwärts; die Pfeile zeigen ihre Tastenkürzel als Tooltip.
- Die Zusammenfassung der Übertragungen zählt auch erledigte Übertragungen, z. B. „0 laufen, 0 warten, 3 erledigt“, mit Einzahlformen wie „1 läuft“.
- Die Dateiliste behält Platz für mindestens fünf Zeilen: In einem niedrigen Fenster schrumpft zuerst die Übertragungsliste (bis auf zwei Zeilen), und die Kopfzeile der Übertragungen wird einzeilig, mit der Auswahl „Wenn die Datei existiert“ und den Aktionen für alle Übertragungen in einem **…**-Menü.
- In einem schmalen Bereich wandern Aktionen, die nicht in eine Zeile passen (z. B. Bearbeiten, Vorschau, Zur anderen Seite kopieren, Kopieren nach …), in ein **…**-Menü des Bereichs.

#### Behoben

- In einem schmalen Fenster schnitt die Einstellungsseite lange Einträge wie den Passwortspeicher ab; unter 720 px steht jetzt jede Beschriftung über ihrem Steuerelement, das die volle Breite bekommt.
- In einem schmalen Fenster wurden die Schaltflächen und die Auswahl „Wenn die Datei existiert“ im Übertragungsbereich sowie die Steuerelemente des Verlaufs abgeschnitten; sie brechen jetzt in weitere Zeilen um.
- In einem schmalen Fenster schnitt die obere Leiste „Befehle“ ab.
- Das Lesezeichen-Menü schnitt seine Einträge ab, weil es nur so breit wie die Schaltfläche war.
- Auf der Seite „Server“ wurde der Server-Editor in einem schmalen Fenster gequetscht; die Serverliste wird jetzt schmaler und ihre Schaltflächen brechen um.
- Lehnt ein Server die anonyme Anmeldung ab, sagen die Seite *Verbinden* und `hoplix-cli` jetzt, dass er anonymen Zugriff vermutlich nicht erlaubt, und schlagen die Anmeldung mit Benutzername und Passwort vor, statt zum Prüfen von Benutzername, Passwort oder Schlüssel aufzufordern.

## [0.6.1] - 2026-11-28

### English

#### Added

- `hoplix-cli`: `--to-password-env <name>` reads the password of the second target in `get`, `put`, `cp`, `compare` and `sync`, so two servers with different passwords work without a terminal. `--from-password-env` is another name for `--password-env`.

#### Changed

- When an SSH server asks the same sign-in questions again, for example after a wrong one-time code or a wrong saved password, the dialog and `hoplix-cli` say that the server did not accept the answer.
- Uploads, downloads and copies in the app (also by drag and drop) and `hoplix-cli get`, `put` and `cp` keep the modification time of the source where the target can set it, as the README describes; before, only synchronising did.
- When a server asks for the password again after a wrong one-time code, Hoplix answers it with the saved or given password once more instead of asking you, and the hint that the server did not accept the answer appears also when the same question comes back later in the sign-in. A password the server rejected is never sent again.
- `hoplix-cli` prints only the error and a pointer to `hoplix-cli help` after a mistake in the arguments instead of the whole help; for a `%` that is not written as `%25` in a URL it says so.
- `hoplix-cli get --resume` reports the bytes that were actually transferred and how many were already there.
- `hoplix-cli sync --dry-run` into a folder that does not exist yet says that the folder would be created and lists what would be copied instead of failing with "not found".

#### Fixed

- The Linux packages (`.deb`, `.rpm`, `.tar.gz`) work again on older distributions such as Debian 12/13 and Ubuntu 22.04/24.04; 0.6.0 required glibc 2.43. They now need glibc 2.35 or newer.
- `hoplix-cli cp`, `sync` and `compare` between S3 and another server accept `--secret-env` and `--password-env` together: the secret is used for S3, the password for the other server.
- WebDAV: sign-in works when folders on the same server use different sign-in methods (Digest, Basic) or realms.
- S3: a wrong secret access key or an unknown access key ID is reported as a failed sign-in with the server's message (for example from Garage) instead of "permission denied".
- Synchronising to targets that cannot keep modification times (S3, WebDAV servers other than Nextcloud and ownCloud) no longer copies all files again on every run in *Mirror* mode, and `compare` no longer reports them as newer: a newer file there counts as unchanged if the size is the same. The sync dialog and `hoplix-cli` point this out.
- S3: an unfinished multipart upload left behind by a crash or a forced exit is removed when the same file is uploaded again. The README now recommends a bucket lifecycle rule for other leftovers.
- A folder download or synchronisation no longer stops at the first name that is not allowed on this system, such as `what?.txt` on Windows: the remaining files are still copied.
- S3: folders whose keys contain an empty part (`//`) open as a normal folder, and downloading the folder above them no longer stops with *not found*.
- WebDAV: an interrupted upload no longer leaves a shortened file on the server that looks complete, and a full quota is reported at once; uploads now announce their size.
- WebDAV: a file the server refuses as too large (HTTP 413) or for lack of space (HTTP 507) is reported with a clear message at once instead of being retried as a lost connection.
- WebDAV: modification times are kept on Nextcloud and ownCloud also with a plain `davs://…/remote.php/dav/files/…` address in `hoplix-cli`.
- WebDAV: moving onto an existing name names the target in the error, not the source.
- `--resume` and *Resume* skip files of the same size also where a connection cannot continue a file (WebDAV uploads, SCP) instead of copying them again.
- `hoplix-cli`: pressing Ctrl+C at a hidden sign-in question no longer leaves the terminal without echo (on Windows the console kept the setting for every program started afterwards). A console that already had echo switched off gets it back.
- `hoplix-cli` on Windows prints one line break after a hidden answer instead of two.
- If the system keyring cannot store a password, for example when the Secret Service is not running on Linux, the site no longer claims a saved password: “Save password” stays unticked, Hoplix asks for the password when connecting and suggests the master password store under Settings → Passwords. If a saved password cannot be read, Hoplix asks for it and keeps it marked as saved. Switching to a master password now works even while the keyring is unavailable. The message disappears from the status bar as soon as a password is saved successfully.
- `hoplix-cli sync` creates every missing level of the target folder instead of failing with "not found" when more than the last folder is missing, on every kind of server. `get`, `put` and `cp` also create missing parent folders of the target.
- `hoplix-cli sync --dry-run` into a folder that does not exist yet no longer claims that local folders, SFTP or FTP cannot keep modification times.
- FTP: `hoplix-cli stat` and the properties dialog show the modification time also on servers without MLST, such as vsftpd; it is read with MDTM.

#### Security

- `hoplix-cli` hides the input before it shows a secret sign-in question, so answers typed or sent early are no longer shown in clear text.
- Downloads, copies and synchronisations of folders only write inside the chosen target folder, whatever names a server lists. Names that would point elsewhere or are not valid file names on this system are skipped and reported: the transfer list shows the job as failed with the skipped names, and `hoplix-cli` prints one warning per name and ends with exit code 1.

### Deutsch

#### Neu

- `hoplix-cli`: `--to-password-env <Name>` liest das Passwort des zweiten Ziels bei `get`, `put`, `cp`, `compare` und `sync`, damit zwei Server mit unterschiedlichen Passwörtern auch ohne Terminal funktionieren. `--from-password-env` ist ein anderer Name für `--password-env`.

#### Geändert

- Stellt ein SSH-Server dieselben Anmeldefragen erneut, etwa nach einem falschen Einmalcode oder einem falschen gespeicherten Passwort, weisen der Dialog und `hoplix-cli` darauf hin, dass der Server die Antwort nicht angenommen hat.
- Uploads, Downloads und Kopien in der App (auch per Ziehen und Ablegen) sowie `hoplix-cli get`, `put` und `cp` behalten die Änderungszeit der Quelle, wo das Ziel sie setzen kann, wie in der README beschrieben; bisher tat das nur das Synchronisieren.
- Fragt ein Server nach einem falschen Einmalcode erneut nach dem Passwort, beantwortet Hoplix das noch einmal mit dem gespeicherten oder angegebenen Passwort, statt dich zu fragen, und der Hinweis, dass der Server die Antwort nicht angenommen hat, erscheint auch, wenn dieselbe Frage später in der Anmeldung wiederkommt. Ein vom Server abgelehntes Passwort wird nie erneut gesendet.
- `hoplix-cli` gibt nach einem Fehler in den Argumenten nur die Fehlermeldung und einen Hinweis auf `hoplix-cli help` aus statt der ganzen Hilfe; bei einem `%` in einer URL, das nicht als `%25` geschrieben ist, sagt es das.
- `hoplix-cli get --resume` meldet die tatsächlich übertragenen Bytes und wie viele schon vorhanden waren.
- `hoplix-cli sync --dry-run` in einen noch nicht vorhandenen Ordner sagt, dass der Ordner angelegt würde, und listet auf, was kopiert würde, statt mit „not found“ abzubrechen.

#### Behoben

- Die Linux-Pakete (`.deb`, `.rpm`, `.tar.gz`) laufen wieder auf älteren Distributionen wie Debian 12/13 und Ubuntu 22.04/24.04; 0.6.0 brauchte glibc 2.43. Sie benötigen jetzt glibc 2.35 oder neuer.
- `hoplix-cli cp`, `sync` und `compare` zwischen S3 und einem anderen Server nehmen `--secret-env` und `--password-env` gemeinsam an: das Geheimnis gilt für S3, das Passwort für den anderen Server.
- WebDAV: Die Anmeldung klappt jetzt auch, wenn Ordner auf demselben Server unterschiedliche Anmeldeverfahren (Digest, Basic) oder Bereiche verwenden.
- S3: Ein falscher geheimer Zugriffsschlüssel oder eine unbekannte Zugriffsschlüssel-ID erscheint als fehlgeschlagene Anmeldung mit der Meldung des Servers (zum Beispiel von Garage) statt als „Zugriff verweigert“.
- Das Synchronisieren zu Zielen, die keine Änderungszeiten übernehmen können (S3, WebDAV-Server außer Nextcloud und ownCloud), kopiert im Modus *Spiegeln* nicht mehr bei jedem Lauf alle Dateien neu, und `compare` meldet sie nicht mehr als neuer: Eine neuere Datei dort gilt bei gleicher Größe als unverändert. Der Synchronisieren-Dialog und `hoplix-cli` weisen darauf hin.
- S3: Ein unfertiger Multipart-Upload, der nach einem Absturz oder gewaltsamen Beenden liegen bleibt, wird entfernt, sobald dieselbe Datei erneut hochgeladen wird. Die README empfiehlt jetzt eine Lifecycle-Regel am Bucket für andere Überbleibsel.
- Das Herunterladen oder Synchronisieren eines Ordners bricht nicht mehr beim ersten Namen ab, der auf diesem System nicht erlaubt ist, etwa `what?.txt` unter Windows: die übrigen Dateien werden trotzdem kopiert.
- S3: Ordner, deren Schlüssel einen leeren Teil (`//`) enthalten, lassen sich normal öffnen, und das Herunterladen des Ordners darüber bricht nicht mehr mit *nicht gefunden* ab.
- WebDAV: Ein abgebrochener Upload hinterlässt auf dem Server keine gekürzte Datei mehr, die vollständig aussieht, und ein volles Kontingent wird sofort gemeldet; Uploads nennen jetzt ihre Größe.
- WebDAV: Lehnt der Server eine Datei als zu groß (HTTP 413) oder wegen fehlenden Platzes (HTTP 507) ab, erscheint sofort eine klare Meldung, statt dass Hoplix es als verlorene Verbindung erneut versucht.
- WebDAV: Änderungszeiten bleiben bei Nextcloud und ownCloud auch mit einer einfachen Adresse `davs://…/remote.php/dav/files/…` in `hoplix-cli` erhalten.
- WebDAV: Beim Verschieben auf einen vorhandenen Namen nennt der Fehler das Ziel statt der Quelle.
- `--resume` und *Fortsetzen* überspringen gleich große Dateien auch dort, wo eine Verbindung eine Datei nicht fortsetzen kann (WebDAV-Uploads, SCP), statt sie neu zu kopieren.
- `hoplix-cli`: Strg+C bei einer verdeckten Anmeldefrage lässt das Terminal nicht mehr ohne Echo zurück (unter Windows behielt die Konsole die Einstellung für alle danach gestarteten Programme). Eine Konsole, bei der das Echo schon ausgeschaltet war, bekommt es zurück.
- `hoplix-cli` gibt unter Windows nach einer verdeckten Antwort einen Zeilenumbruch aus statt zwei.
- Kann der Schlüsselbund des Systems ein Passwort nicht speichern, etwa weil unter Linux kein Secret Service läuft, gibt der Server nicht mehr vor, ein Passwort gespeichert zu haben: „Passwort speichern“ bleibt abgewählt, Hoplix fragt beim Verbinden nach dem Passwort und schlägt den Speicher mit Master-Passwort unter Einstellungen → Passwörter vor. Lässt sich ein gespeichertes Passwort nicht lesen, fragt Hoplix danach und lässt es als gespeichert markiert. Der Wechsel zum Master-Passwort klappt jetzt auch, solange der Schlüsselbund nicht verfügbar ist. Die Meldung verschwindet aus der Statusleiste, sobald ein Passwort erfolgreich gespeichert wurde.
- `hoplix-cli sync` legt alle fehlenden Ebenen des Zielordners an, statt mit „not found“ abzubrechen, wenn mehr als der letzte Ordner fehlt, bei jeder Art von Server. Auch `get`, `put` und `cp` legen fehlende übergeordnete Ordner des Ziels an.
- `hoplix-cli sync --dry-run` in einen noch nicht vorhandenen Ordner behauptet nicht mehr, dass lokale Ordner, SFTP oder FTP keine Änderungszeiten übernehmen können.
- FTP: `hoplix-cli stat` und der Eigenschaften-Dialog zeigen die Änderungszeit auch bei Servern ohne MLST wie vsftpd; sie wird per MDTM gelesen.

#### Sicherheit

- `hoplix-cli` verdeckt die Eingabe, bevor eine geheime Anmeldefrage erscheint, damit früh getippte oder gesendete Antworten nicht mehr im Klartext zu sehen sind.
- Beim Herunterladen, Kopieren und Synchronisieren von Ordnern landen Dateien nur noch im gewählten Zielordner, egal welche Namen ein Server auflistet. Namen, die woandershin zeigen würden oder auf diesem System keine gültigen Dateinamen sind, werden übersprungen und gemeldet: die Transferliste zeigt den Auftrag als fehlgeschlagen mit den übersprungenen Namen, `hoplix-cli` gibt pro Name eine Warnung aus und endet mit Code 1.

## [0.6.0] - 2026-11-28

### English

#### Added

- Portable mode: with the file `hoplix.portable` next to the program (included in the portable ZIP), Hoplix keeps all configuration in the `config` folder beside it; saved passwords then go to the file encrypted with a master password by default.
- `.deb` and `.rpm` packages for Linux with a menu entry and icons.
- Optional *Permissions* and *Owner* columns in the file list (*Settings → General*).
- Search results can be copied to another tab or pane with the copy buttons or by dragging them there.
- WebDAV over HTTPS (`davs://`) and HTTP (`dav://`) with Digest or Basic sign-in, a configurable base path (e.g. `/remote.php/dav/files/<user>/` for Nextcloud), certificate trust like FTPS and proxy support, in the app and in `hoplix-cli`; downloads continue where they stopped, interrupted uploads start again because WebDAV cannot append.
- S3 and S3-compatible storage (MinIO, Ceph, Garage …): buckets with folders, uploads and downloads with resume, multipart uploads for large files, renaming, deleting and new folders; endpoint, region, path-style addresses and optional HTTP for local test servers.
- `hoplix-cli` accepts `s3://bucket/path` with `--endpoint`, `--region`, `--path-style`, `--access-key`, `--secret-env` and `--session-token-env`.
- SCP connections (`scp://`) for servers without SFTP, with the same SSH sign-in, host key check, jump host and proxy; SCP cannot resume, so interrupted files are copied again.
- Sign-in questions from SSH servers (keyboard-interactive, e.g. one-time codes) are asked in a dialog that names the server or jump host; answers are never saved. The saved password answers a plain "Password:" question once.
- `hoplix-cli` asks SSH sign-in questions on the terminal and accepts `scp://` targets.

#### Changed

- The site editor shows the FTP options for FTP sites only.
- The conflict dialog offers *Resume* only where the connection can continue the file.

### Deutsch

#### Neu

- Portabler Modus: Mit der Datei `hoplix.portable` neben dem Programm (in der portablen ZIP enthalten) speichert Hoplix die gesamte Konfiguration im Ordner `config` daneben; gespeicherte Passwörter landen dann standardmäßig in der mit einem Master-Passwort verschlüsselten Datei.
- Pakete `.deb` und `.rpm` für Linux mit Menüeintrag und Icons.
- Optionale Spalten *Berechtigungen* und *Besitzer* in der Dateiliste (*Einstellungen → Allgemein*).
- Suchergebnisse lassen sich mit den Kopier-Buttons oder durch Ziehen in einen anderen Tab oder Bereich kopieren.
- WebDAV über HTTPS (`davs://`) und HTTP (`dav://`) mit Digest- oder Basic-Anmeldung, einstellbarem Basispfad (z. B. `/remote.php/dav/files/<benutzer>/` bei Nextcloud), Zertifikatsvertrauen wie bei FTPS und Proxy, in der App und in `hoplix-cli`; Downloads gehen dort weiter, wo sie aufgehört haben, abgebrochene Uploads beginnen neu, weil WebDAV nicht anhängen kann.
- S3 und S3-kompatibler Speicher (MinIO, Ceph, Garage …): Buckets mit Ordnern, Hoch- und Herunterladen mit Fortsetzen, Multipart-Uploads für große Dateien, Umbenennen, Löschen und neue Ordner; Endpunkt, Region, Adressen im Pfadstil und wahlweise HTTP für lokale Testserver.
- `hoplix-cli` nimmt `s3://bucket/pfad` mit `--endpoint`, `--region`, `--path-style`, `--access-key`, `--secret-env` und `--session-token-env` an.
- SCP-Verbindungen (`scp://`) für Server ohne SFTP, mit derselben SSH-Anmeldung, Schlüsselprüfung, Jump-Host und Proxy; SCP kann nicht fortsetzen, abgebrochene Dateien werden neu kopiert.
- Anmeldefragen von SSH-Servern (keyboard-interactive, z. B. Einmalcodes) erscheinen in einem Dialog, der den Server oder Jump-Host nennt; die Antworten werden nie gespeichert. Das gespeicherte Passwort beantwortet eine einfache Frage „Password:“ einmal.
- `hoplix-cli` stellt SSH-Anmeldefragen im Terminal und nimmt `scp://`-Ziele an.

#### Geändert

- Der Server-Editor zeigt die FTP-Optionen nur noch bei FTP-Servern.
- Der Konfliktdialog bietet *Fortsetzen* nur an, wenn die Verbindung die Datei fortsetzen kann.

## [0.5.0] - 2026-11-26

### English

#### Added

- Filter field above the file list (Ctrl+F): part of a name or `*`/`?` wildcards, shows "x of y items"; Esc clears it.
- Back and forward through visited folders per tab (Alt+←/→, mouse buttons, ← → buttons).
- Bookmarks for local folders and per saved site (Ctrl+B), with a list next to the path field, editing, the command palette and site export.
- Search in subfolders (Ctrl+Shift+F) for local and remote tabs, with depth limit, live results and stop; a double-click opens the folder of a result.
- Properties dialog (Alt+Enter) with size (folders on demand), modification time, owner, group and permissions; change permissions on SFTP, FTP (`SITE CHMOD`) and Linux, also recursively for files or folders.
- Preview pane (F3) next to the file list: type, size and date of the selected file and the beginning of text files (UTF-8, UTF-16, Windows-1252); files on servers are read into memory only, larger ones on request (*Settings → Preview*).
- Drop files and folders from Explorer or your file manager onto a tab or pane to upload or copy them there.
- Copy path (Ctrl+Shift+C) copies the paths of the selection, as `sftp://user@host/path` for servers and without passwords.
- Unfinished transfers are kept and come back paused after a restart; transfers to a server wait for its connection and continue with *Connect*.
- Transfer history in the Transfers panel with filter, copy, CSV and text export.
- Optional checksum check after each file (SHA-256 locally; FTP HASH/XSHA256/XSHA1/XMD5/XCRC; SFTP check-file/md5-hash), otherwise a size check; mismatches fail and are copied again on *Retry*.
- `hoplix-cli chmod [-r]`, `hoplix-cli find` with `--depth`, and `--verify` for `get`, `put`, `cp` and `sync`; `stat` shows permissions, owner and group.

#### Changed

- The preview pane leaves room for the file list: the Name column always stays visible, Type and Modified hide first in narrow panes, and the divider stops before the list.
- Long paths in the transfer history and queue stay on one line, shortened in the middle with the file name visible and the full text as a tooltip.
- In small windows and in German, the action row above the file list wraps onto a second line and the path field gets its own line instead of running into the neighbouring pane or shrinking to nothing.

### Deutsch

#### Neu

- Filterfeld über der Dateiliste (Strg+F): Teil eines Namens oder Platzhalter `*`/`?`, zeigt „x von y Einträgen“; Esc leert es.
- Zurück und vorwärts durch die besuchten Ordner je Tab (Alt+←/→, Maustasten, Buttons ← →).
- Lesezeichen für lokale Ordner und je gespeichertem Server (Strg+B), mit Liste neben dem Pfadfeld, Bearbeiten, Befehlspalette und Serverexport.
- Suche in Unterordnern (Strg+Umschalt+F) für lokale und Server-Tabs, mit Tiefenlimit, laufenden Ergebnissen und Stopp; ein Doppelklick öffnet den Ordner eines Treffers.
- Eigenschaften-Dialog (Alt+Eingabe) mit Größe (Ordner auf Wunsch), Änderungszeit, Besitzer, Gruppe und Berechtigungen; Berechtigungen ändern bei SFTP, FTP (`SITE CHMOD`) und unter Linux, auch rekursiv für Dateien oder Ordner.
- Vorschau (F3) neben der Dateiliste: Typ, Größe und Datum der ausgewählten Datei und der Anfang von Textdateien (UTF-8, UTF-16, Windows-1252); Dateien auf Servern werden nur in den Arbeitsspeicher gelesen, größere nur auf Wunsch (*Einstellungen → Vorschau*).
- Dateien und Ordner aus dem Explorer bzw. der Dateiverwaltung auf einen Tab oder Bereich ziehen, um sie dorthin hochzuladen oder zu kopieren.
- Pfad kopieren (Strg+Umschalt+C) kopiert die Pfade der Auswahl, für Server als `sftp://benutzer@host/pfad` und ohne Passwörter.
- Unfertige Übertragungen bleiben erhalten und sind nach einem Neustart pausiert wieder da; Übertragungen zu einem Server warten auf dessen Verbindung und laufen mit *Verbinden* weiter.
- Übertragungsverlauf im Bereich Übertragungen mit Filter, Kopieren sowie Export als CSV und Text.
- Optionale Prüfsummenprüfung nach jeder Datei (SHA-256 lokal; FTP HASH/XSHA256/XSHA1/XMD5/XCRC; SFTP check-file/md5-hash), sonst Größenprüfung; Abweichungen schlagen fehl und werden mit *Wiederholen* neu kopiert.
- `hoplix-cli chmod [-r]`, `hoplix-cli find` mit `--depth` sowie `--verify` für `get`, `put`, `cp` und `sync`; `stat` zeigt Berechtigungen, Besitzer und Gruppe.

#### Geändert

- Die Vorschau lässt der Dateiliste Platz: Die Namensspalte bleibt immer sichtbar, in schmalen Bereichen werden zuerst Typ und Geändert ausgeblendet, und der Teiler stoppt vor der Liste.
- Lange Pfade in Übertragungsverlauf und Warteschlange bleiben einzeilig, in der Mitte gekürzt mit sichtbarem Dateinamen und vollem Text als Tooltip.
- In kleinen Fenstern und auf Deutsch bricht die Aktionszeile über der Dateiliste in eine zweite Zeile um, und das Pfadfeld bekommt eine eigene Zeile, statt in den Nachbarbereich zu ragen oder auf null zu schrumpfen.

## [0.4.0] - 2026-11-26

### English

#### Added

- Sign in to SFTP servers with the SSH agent (Windows OpenSSH agent, Pageant or `SSH_AUTH_SOCK`), on the Connect page and in the site editor, with clear messages when no agent runs or no key is accepted.
- Connect through an SSH jump host (SFTP) and through a SOCKS5 or HTTP CONNECT proxy (SFTP, FTP and FTPS in passive mode), on the Connect page and in the site editor; their passwords can be saved like the site password and are included when switching the password store, exporting and deleting sites.
- Advanced site settings: connection timeout, keep-alive interval, FTP active or passive mode, "use the server's address for passive mode", file name encoding UTF-8 or Windows-1252/Latin-1, and parallel transfers per site.
- Recent connections on the Connect page (last 10, never passwords), also in the command palette; they include jump host and proxy and can be switched off in *Settings → Connections*.
- Export and import of the site list, optionally with saved passwords in an encrypted file.
- `hoplix-cli`: `--agent`, `--jump`, `--jump-key`, `--jump-password-env`, `--jump-agent`, `--proxy`, `--proxy-user`, `--proxy-password-env`, and `sites export` / `sites import`; saved sites use their jump host and proxy.

#### Changed

- The transfer queue respects a per-site limit in addition to the overall and per-direction limits; waiting transfers show why.
- In the site manager, Import and Export have their own row below the list.

#### Security

- A server key or certificate you confirm only applies to the host and port it was shown for; with a jump host, every hop is confirmed separately and "Always trust" only saves the confirmed host.

### Deutsch

#### Neu

- Anmeldung an SFTP-Servern über den SSH-Agenten (Windows-OpenSSH-Agent, Pageant oder `SSH_AUTH_SOCK`) auf der Verbindungsseite und im Server-Editor, mit klaren Meldungen, wenn kein Agent läuft oder kein Schlüssel angenommen wird.
- Verbindung über einen SSH-Jump-Host (SFTP) und über einen SOCKS5- oder HTTP-CONNECT-Proxy (SFTP, FTP und FTPS im passiven Modus), auf der Verbindungsseite und im Server-Editor; ihre Passwörter lassen sich wie das Server-Passwort speichern und werden beim Wechsel des Passwortspeichers, beim Export und beim Löschen berücksichtigt.
- Erweiterte Server-Einstellungen: Verbindungs-Timeout, Keep-alive-Abstand, aktiver oder passiver FTP-Modus, „Adresse des Servers für den passiven Modus verwenden“, Zeichensatz der Dateinamen UTF-8 oder Windows-1252/Latin-1 und gleichzeitige Übertragungen pro Server.
- Letzte Verbindungen auf der Seite „Verbinden“ (die letzten 10, nie Passwörter), auch in der Befehlspalette; sie enthalten Jump-Host und Proxy und lassen sich unter *Einstellungen → Verbindungen* abschalten.
- Export und Import der Serverliste, wahlweise mit gespeicherten Passwörtern in einer verschlüsselten Datei.
- `hoplix-cli`: `--agent`, `--jump`, `--jump-key`, `--jump-password-env`, `--jump-agent`, `--proxy`, `--proxy-user`, `--proxy-password-env` sowie `sites export` / `sites import`; gespeicherte Server nutzen ihren Jump-Host und Proxy.

#### Geändert

- Die Übertragungswarteschlange beachtet zusätzlich zur Gesamtgrenze und zu den Grenzen je Richtung eine Grenze pro Server; wartende Übertragungen zeigen den Grund.
- In der Server-Verwaltung haben Importieren und Exportieren eine eigene Zeile unter der Liste.

#### Sicherheit

- Ein bestätigter Serverschlüssel oder ein bestätigtes Zertifikat gilt nur für den Host und Port, für den es angezeigt wurde; bei einem Jump-Host wird jeder Hop einzeln bestätigt, und „Immer vertrauen“ speichert nur den bestätigten Host.

## [0.3.0] - 2026-11-24

### English

#### Added

- Update check: Hoplix looks for a new version once a day in the background (can be switched off in *Settings → Updates*), or right away with *Check now*. Nothing is downloaded or installed.
- When a new version is available, Hoplix tells you once and keeps a small link to the release page in the status bar until you have installed it.
- Separate limits for parallel downloads and uploads next to the overall limit; a copy between two servers counts as both.
- Download and upload speed limits in KiB/s or MiB/s, shared by all running transfers of that direction and applied right away.
- Adjustable retries after a dropped connection (0 to 10, default 3) and first retry delay (1 to 60 seconds, doubling).
- Option to switch off automatic reconnecting of dropped SFTP sessions.
- `hoplix-cli`: `--retries`, `--retry-delay`, `--limit-download` and `--limit-upload` for `get`, `put`, `cp` and `sync`.

#### Changed

- The settings page is grouped into General, Transfers, Connections, Passwords, Editing and Updates and scrolls in small windows.
- The editor setting accepts a command line with arguments, for example `code --wait %1`; `%1` stands for the file, otherwise the file is added at the end.
- An active comparison follows the active tab: switching, opening or closing tabs compares the newly active tab, and the comparison ends when no second tab is left.

#### Fixed

- Temporary edit folders left behind after a crash are removed the next time Hoplix starts.

### Deutsch

#### Neu

- Update-Prüfung: Hoplix sucht einmal am Tag im Hintergrund nach einer neuen Version (abschaltbar unter *Einstellungen → Updates*) oder sofort mit *Jetzt prüfen*. Es wird nichts heruntergeladen oder installiert.
- Gibt es eine neue Version, weist Hoplix einmal darauf hin und zeigt danach einen kleinen Link zur Release-Seite in der Statusleiste, bis sie installiert ist.
- Eigene Grenzen für gleichzeitige Downloads und Uploads neben der Gesamtgrenze; eine Kopie zwischen zwei Servern zählt für beide.
- Tempolimits für Downloads und Uploads in KiB/s oder MiB/s, gemeinsam für alle laufenden Übertragungen einer Richtung und sofort wirksam.
- Einstellbare Wiederholungen nach einem Verbindungsabbruch (0 bis 10, Standard 3) und erste Wartezeit (1 bis 60 Sekunden, jede weitere doppelt so lang).
- Automatisches Neuverbinden abgebrochener SFTP-Sitzungen lässt sich abschalten.
- `hoplix-cli`: `--retries`, `--retry-delay`, `--limit-download` und `--limit-upload` für `get`, `put`, `cp` und `sync`.

#### Geändert

- Die Einstellungsseite ist in Allgemein, Übertragungen, Verbindungen, Passwörter, Bearbeiten und Updates gegliedert und scrollt bei kleinen Fenstern.
- Die Editor-Einstellung nimmt eine Befehlszeile mit Argumenten, zum Beispiel `code --wait %1`; `%1` steht für die Datei, sonst wird die Datei am Ende angehängt.
- Ein laufender Vergleich folgt dem aktiven Tab: Wechseln, Öffnen oder Schließen von Tabs vergleicht den neu aktiven Tab, und der Vergleich endet, wenn kein zweiter Tab mehr übrig ist.

#### Behoben

- Nach einem Absturz zurückgebliebene temporäre Bearbeitungsordner werden beim nächsten Start gelöscht.

## [0.2.1] - 2026-11-24

### English

#### Security

- `hoplix-cli sites` no longer shows user names or which sites have a saved password, so the list can be shared or logged without revealing accounts.
- The encrypted password file (master password) now creates its salts and nonces directly from the system's random number generator, without an intermediate buffer.

### Deutsch

#### Sicherheit

- `hoplix-cli sites` zeigt keine Benutzernamen mehr und auch nicht, für welche Server ein Passwort gespeichert ist; die Liste lässt sich so teilen oder protokollieren, ohne Konten preiszugeben.
- Die verschlüsselte Passwortdatei (Master-Passwort) erzeugt Salts und Nonces jetzt direkt aus dem Zufallszahlengenerator des Systems, ohne Zwischenpuffer.

## [0.2.0] - 2026-11-24

### English

#### Added

- Open files with the default program (double-click, Enter) or edit them in an editor of your choice (F4); files from a server are downloaded to a temporary folder, watched for changes and uploaded again on request or automatically.
- Compare two folders (Ctrl+D): differences are marked in both file lists, optionally including subfolders, with a filter for only the differences.
- Synchronise two folders (Ctrl+Shift+D) in one direction or both ways, as update or mirror, optionally deleting files missing on the source, with exclude patterns and a preview before starting; copied files keep their modification time.
- `hoplix-cli compare` and `hoplix-cli sync` (with `--dry-run`, `--delete`, `--mirror`, `--size-only`, `--skip-hidden` and `--exclude`).
- The licenses of the libraries used are included with the program (`THIRD-PARTY-LICENSES.txt`).

### Deutsch

#### Neu

- Dateien mit dem Standardprogramm öffnen (Doppelklick, Eingabetaste) oder in einem frei wählbaren Editor bearbeiten (F4); Dateien vom Server werden in einen temporären Ordner heruntergeladen, auf Änderungen beobachtet und auf Wunsch oder automatisch wieder hochgeladen.
- Zwei Ordner vergleichen (Strg+D): Unterschiede werden in beiden Dateilisten markiert, auf Wunsch mit Unterordnern und mit einem Filter für nur die Unterschiede.
- Zwei Ordner synchronisieren (Strg+Umschalt+D) in eine oder beide Richtungen, als Aktualisieren oder Spiegeln, auf Wunsch mit Löschen von Dateien, die in der Quelle fehlen, mit Ausschlussmustern und Vorschau vor dem Start; kopierte Dateien behalten ihre Änderungszeit.
- `hoplix-cli compare` und `hoplix-cli sync` (mit `--dry-run`, `--delete`, `--mirror`, `--size-only`, `--skip-hidden` und `--exclude`).
- Die Lizenzen der verwendeten Bibliotheken liegen dem Programm bei (`THIRD-PARTY-LICENSES.txt`).

## [0.1.0] - 2026-11-24

### English

#### Added

- Browse local folders in tabs, sort by name, type, size or modification date.
- Connect to SFTP servers with a password or key file; unknown server keys are shown for confirmation, changed keys are refused.
- Connect to FTP and FTPS servers (explicit and implicit TLS); untrusted certificates are shown with their fingerprint for confirmation, plain FTP shows a warning.
- Create, rename and delete files and folders, locally and on the server; select several entries with Ctrl and Shift.
- Transfer files and folders between any two tabs or panes (upload, download, server to server) by drag and drop or with *Copy to…*, several at the same time.
- Transfer panel with progress, speed and remaining time; pause, resume, cancel and retry transfers, which continue where they stopped and retry automatically after connection errors.
- Ask what to do with existing files (overwrite, resume, keep both, skip), optionally for all of them.
- Site manager with nested folders: save, edit, duplicate and delete servers with their remote and local start folders and notes, and connect with a double-click.
- Save passwords and key passphrases in the Windows Credential Manager or the Linux system keyring, or encrypted with a master password.
- Command-line tool `hoplix-cli` for listing, downloading, uploading and copying between servers (also whole folders with `-r`, with resume and progress), creating, moving and deleting, also with saved sites (`hoplix-cli sites`, `site://name/path`).
- Keyboard shortcuts for the file list (Enter, Backspace, F2, F5, Del, arrows with Shift, Ctrl+A, Ctrl+T/W, Ctrl+Tab) and a command palette (Ctrl+K) that also connects to saved sites.
- *Modified* column with the date of the last change in local time, sortable.
- Open tabs and the window size and position are restored after a restart; tabs of saved sites come back unconnected and connect with one click.
- SFTP connections reconnect automatically after a dropped session, so transfers and browsing continue.
- Light and dark appearance, following the system or chosen manually.
- Modern (tabs) and classic (two panes) layout.
- English and German interface.
- App icon, version information in the programs and a title bar in the colours of the current theme on Windows.

#### Fixed

- Dragging files from the right pane onto the left pane in the classic layout now copies them.
- Clicking a command in the command palette closes the palette.
- Switching between light and dark from the command palette also recolours the title bar on Windows.
- Long fingerprints and paths in dialogs wrap instead of being cut off, and long setting values stay on one line.
- The copy buttons no longer move when the selection changes.
- Tab and Shift+Tab move between input fields.
- Changing the connection details on the Connect page no longer keeps them linked to a saved site.
- The file list scrolls only when the selected entry leaves the visible area, instead of jumping.
- Secondary and delete buttons and notices are easier to read in both themes.

### Deutsch

#### Neu

- Lokale Ordner in Tabs durchsuchen, nach Name, Typ, Größe oder Änderungsdatum sortieren.
- Verbindung zu SFTP-Servern mit Passwort oder Schlüsseldatei; unbekannte Serverschlüssel werden zur Bestätigung angezeigt, geänderte abgelehnt.
- Verbindung zu FTP- und FTPS-Servern (explizites und implizites TLS); nicht vertrauenswürdige Zertifikate werden mit Fingerabdruck zur Bestätigung angezeigt, bei reinem FTP erscheint eine Warnung.
- Dateien und Ordner anlegen, umbenennen und löschen, lokal und auf dem Server; mehrere Einträge mit Strg und Umschalt auswählen.
- Dateien und Ordner zwischen zwei beliebigen Tabs oder Bereichen übertragen (Hochladen, Herunterladen, von Server zu Server), per Ziehen und Ablegen oder über *Kopieren nach …*, mehrere gleichzeitig.
- Bereich für Übertragungen mit Fortschritt, Geschwindigkeit und Restzeit; Übertragungen pausieren, fortsetzen, abbrechen und wiederholen, sie machen dort weiter, wo sie aufgehört haben, und versuchen es nach Verbindungsfehlern selbst erneut.
- Nachfrage bei vorhandenen Dateien (überschreiben, fortsetzen, beide behalten, überspringen), auf Wunsch für alle.
- Server-Verwaltung mit verschachtelten Ordnern: Server mit Start-Ordnern auf dem Server und lokal sowie Notizen speichern, bearbeiten, duplizieren und löschen, Verbinden per Doppelklick.
- Passwörter und Passphrasen in der Windows-Anmeldeinformationsverwaltung bzw. im Schlüsselbund unter Linux speichern oder mit einem Master-Passwort verschlüsselt.
- Kommandozeilenwerkzeug `hoplix-cli` zum Auflisten, Herunter- und Hochladen sowie Kopieren zwischen Servern (auch ganze Ordner mit `-r`, mit Fortsetzen und Fortschritt), Anlegen, Verschieben und Löschen, auch mit gespeicherten Servern (`hoplix-cli sites`, `site://Name/Pfad`).
- Tastenkürzel für die Dateiliste (Eingabe, Rücktaste, F2, F5, Entf, Pfeiltasten mit Umschalt, Strg+A, Strg+T/W, Strg+Tab) und eine Befehlspalette (Strg+K), die auch mit gespeicherten Servern verbindet.
- Spalte *Geändert* mit dem Datum der letzten Änderung in Ortszeit, sortierbar.
- Offene Tabs sowie Größe und Position des Fensters werden nach einem Neustart wiederhergestellt; Tabs gespeicherter Server kommen unverbunden zurück und verbinden sich mit einem Klick.
- SFTP-Verbindungen bauen sich nach einem Abbruch selbst wieder auf, Übertragungen und Durchsuchen laufen weiter.
- Helle und dunkle Darstellung, wie im System oder fest gewählt.
- Moderne (Tabs) und klassische (zwei Bereiche) Ansicht.
- Oberfläche auf Englisch und Deutsch.
- Programmsymbol, Versionsinfo in den Programmen und unter Windows eine Titelleiste in den Farben des aktuellen Designs.

#### Behoben

- Dateien, die in der klassischen Ansicht vom rechten in den linken Bereich gezogen werden, werden jetzt kopiert.
- Ein Klick auf einen Befehl in der Befehlspalette schließt die Palette.
- Das Umschalten zwischen hell und dunkel über die Befehlspalette färbt unter Windows auch die Titelleiste um.
- Lange Fingerabdrücke und Pfade in Dialogen werden umgebrochen statt abgeschnitten, lange Werte in den Einstellungen bleiben auf einer Zeile.
- Die Kopierknöpfe verschieben sich nicht mehr, wenn sich die Auswahl ändert.
- Tab und Umschalt+Tab wechseln zwischen den Eingabefeldern.
- Werden die Verbindungsdaten auf der Verbindungsseite geändert, sind sie nicht mehr mit einem gespeicherten Server verknüpft.
- Die Dateiliste scrollt nur noch, wenn der ausgewählte Eintrag den sichtbaren Bereich verlässt, statt zu springen.
- Nebenknöpfe, Löschknöpfe und Hinweise sind in beiden Designs besser lesbar.
