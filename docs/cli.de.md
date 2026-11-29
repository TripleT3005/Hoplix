# hoplix-cli

[← Zurück zur README](../README.md#deutsch) · [English](cli.md)

`hoplix-cli` bietet dieselben Vorgänge ohne Fenster:

## Beispiele


```sh
hoplix-cli ls sftp://user@example.com/var/www --key ~/.ssh/id_ed25519
hoplix-cli get sftp://user@example.com/~/backup.tar.gz . --password-env HOPLIX_PASSWORD --resume
hoplix-cli put report.pdf sftp://user@example.com:2222/srv/files/ --key id_ed25519 --passphrase-env KEY_PASS
hoplix-cli ls ftpes://user@example.com/www --password-env HOPLIX_PASSWORD
hoplix-cli get ftp://ftp.example.com/pub/readme.txt .
hoplix-cli ls sftp://user@internal.example.com/srv --agent --jump user@bastion.example.com --jump-agent
hoplix-cli get ftpes://user@example.com/www/index.html . --password-env HOPLIX_PASSWORD --proxy socks5://proxy.example.com --proxy-user me --proxy-password-env PROXY_PASSWORD
hoplix-cli put -r website sftp://user@example.com/var/www --key id_ed25519 --skip-existing
hoplix-cli cp -r sftp://user@old.example.com/srv/data sftp://user@new.example.com/srv/ --key id_ed25519
hoplix-cli compare -r website sftp://user@example.com/var/www --key id_ed25519
hoplix-cli sync -r website sftp://user@example.com/var/www --key id_ed25519 --delete --exclude "*.tmp" --dry-run
hoplix-cli watch -r website sftp://user@example.com/var/www --key id_ed25519 --interval 5
hoplix-cli find sftp://user@example.com/var/www "*.log" --depth 3 --key id_ed25519
hoplix-cli chmod -r 755 sftp://user@example.com/var/www/cgi-bin --key id_ed25519
hoplix-cli rename sftp://user@example.com/photos "Holiday [D] [C][E]" --find IMG_ --dry-run --key id_ed25519
hoplix-cli keygen --comment user@example.com --passphrase-env KEY_PASS ~/.ssh/hoplix_example_ed25519
hoplix-cli copy-id --key ~/.ssh/hoplix_example_ed25519.pub sftp://user@example.com --password-env HOPLIX_PASSWORD
hoplix-cli ls s3://my-bucket/backups --region eu-central-1 --access-key demo-access --secret-env S3_SECRET
hoplix-cli put -r photos s3://my-bucket/photos --endpoint http://192.168.1.20:9000 --path-style --access-key demo-access --secret-env S3_SECRET
```

Gespeicherte Server lassen sich ebenfalls als Ziel angeben, mit ihrem gespeicherten Passwort bzw. ihrer Passphrase:

```sh
hoplix-cli sites
hoplix-cli ls "site://Web server/var/www"
hoplix-cli get site://Work%2FBackup/~/backup.tar.gz . --master-password-env HOPLIX_MASTER
hoplix-cli sites export sites.hoplix-sites
hoplix-cli sites export work.hoplix-sites --group Work --include-passwords --password-env EXPORT_PASSWORD
hoplix-cli sites import work.hoplix-sites --password-env EXPORT_PASSWORD --group "Vom Laptop"
```

## Befehle und Optionen

Befehle: `ls`, `stat`, `get [-r]`, `put [-r]`, `cp [-r]`, `mkdir`, `rm [-r]`, `mv`, `chmod [-r]`, `find`, `rename`, `compare [-r]`, `sync [-r]`, `watch [-r]`, `sites`, `keygen`, `copy-id`. `keygen <Datei>` erzeugt einen Ed25519-Schlüssel im OpenSSH-Format als `<Datei>` und `<Datei>.pub` und gibt Fingerabdruck und öffentlichen Schlüssel aus (nie den privaten); `--comment` setzt den Kommentar (Standard `benutzer@computer`), `--passphrase-env` verschlüsselt den Schlüssel mit der Passphrase aus dieser Variable, und vorhandene Dateien werden nur mit `--overwrite` ersetzt. `copy-id --key <Datei.pub> <Ziel>` meldet sich einmal an einem `sftp://`-, `scp://`- oder `site://`-Ziel an (mit `--password-env`, `--agent` oder dem gespeicherten Passwort) und trägt den öffentlichen Schlüssel wie die App in `~/.ssh/authorized_keys` ein. `-r` kopiert Ordner samt Inhalt; `cp` kopiert zwischen zwei beliebigen Zielen, auch von einem Server zum anderen. Ist das Ziel ein vorhandener Ordner, landet die Quelle darin, sonst bekommt sie den Namen des Ziels. Vorhandene Dateien werden überschrieben, außer du gibst `--resume` (kleinere Dateien fertig übertragen, gleich große überspringen), `--skip-existing` oder `--keep-both` an. Wie die App behalten `get`, `put` und `cp` die Änderungszeit der Quelle, wo das Ziel sie setzen kann. `--retries <n>` (0 bis 10, Standard 3) und `--retry-delay <Sekunden>` (1 bis 60, Standard 1; jede weitere Wartezeit ist doppelt so lang) legen die Wiederholungen nach einem Verbindungsabbruch fest. `--limit-download <Rate>` und `--limit-upload <Rate>` begrenzen das Tempo, zum Beispiel `500K` oder `2M` (eine Zahl ohne Einheit bedeutet KiB/s, `0` unbegrenzt); eine Kopie zwischen zwei Servern begrenzen beide. Diese vier Optionen gelten für `get`, `put`, `cp`, `sync` und `watch`. `--verify` (ebenfalls für `get`, `put`, `cp`, `sync` und `watch`) vergleicht jede kopierte Datei wie die App mit ihrem Original und gibt pro Datei eine Zeile aus: `verified (SHA-256)`, `size checked (no checksum support)` oder `MISMATCH (…)`, womit der Befehl fehlschlägt. Warteschlange und Verlauf gibt es nur in der App. Den Fortschritt zeigt das Werkzeug auf stderr, wenn das ein Terminal ist. `sites` listet Namen und Adresse jedes Servers auf, ohne Benutzernamen. Server werden über ihren Namen oder `Gruppe/Name` angesprochen (`/` als `%2F` schreiben); `--password-env` oder `--key` ersetzen das gespeicherte Geheimnis. Mit Master-Passwort gibst du dessen Umgebungsvariable mit `--master-password-env` an. Server als Ziel nutzen ihre erweiterten Einstellungen (Timeouts, Keep-alive, FTP-Modus und Zeichensatz), und `sync` lässt höchstens so viele Übertragungen gleichzeitig laufen, wie die Server erlauben. `sites export <Datei>` schreibt alle Server oder mit `--group <Name>` eine Gruppe ohne Passwörter in eine Datei; `--include-passwords` nimmt die gespeicherten Passwörter mit und verschlüsselt die Datei mit dem Passwort aus der Umgebungsvariable, die `--password-env` nennt. `sites import <Datei>` fügt die Server in die Gruppe `Imported <Datum>` (Datum in UTC) oder die mit `--group` angegebene Gruppe ein; eine verschlüsselte Datei braucht `--password-env`. `--folder` funktioniert weiter als alter Name von `--group`. Gespeicherte Passwörter in einer Master-Passwort-Datei brauchen bei beiden Befehlen `--master-password-env`. URLs beginnen mit `sftp://`, `ftp://`, `ftpes://` (FTPS, explizites TLS), `ftps://` (FTPS, implizites TLS), `davs://` (WebDAV über HTTPS) oder `dav://` (WebDAV über unverschlüsseltes HTTP); FTP-URLs ohne Benutzer melden sich anonym an. Bei WebDAV ist der Pfad der URL der vollständige Pfad auf dem Server, zum Beispiel `davs://benutzer@cloud.example.com/remote.php/dav/files/benutzer/Dokumente`; Server als Ziel nutzen den gespeicherten Basispfad. Passwörter und Passphrasen liest das Werkzeug nur aus Umgebungsvariablen, deren Namen du angibst, nie von der Befehlszeile. Unbekannte Serverschlüssel und nicht vertrauenswürdige Zertifikate werden abgelehnt, außer du gibst `--accept-host-key` (nur dieser Aufruf) oder `--remember-host-key` an. `hoplix-cli help` zeigt alle Optionen.

## SSH-Agent, Jump-Host und Proxy

`--agent` meldet sich mit den Schlüsseln des laufenden SSH-Agenten an (SFTP und SCP): unter Windows beim OpenSSH-Agenten (`\\.\pipe\openssh-ssh-agent` oder die Pipe aus `SSH_AUTH_SOCK`) und bei Pageant, unter Linux beim Agenten aus `SSH_AUTH_SOCK`; Hoplix probiert jeden Schlüssel, den der Agent anbietet. `--jump user@host[:port]` verbindet über einen SSH-Jump-Host mit dem SFTP- oder SCP-Server und meldet sich dort mit `--jump-key <Datei>` (mit `--jump-passphrase-env <Name>`, wenn der Schlüssel eine Passphrase hat), `--jump-password-env <Name>` oder `--jump-agent` an; der Serverschlüssel des Jump-Hosts wird wie jeder andere geprüft. `--proxy socks5://host[:port]` (SOCKS5, Standardport 1080, der Proxy löst Hostnamen auf) oder `--proxy http://host[:port]` (HTTP CONNECT, Standardport 8080) leitet die Verbindungen über einen Proxy; verlangt er eine Anmeldung, kommen `--proxy-user <Name>` und `--proxy-password-env <Name>` dazu. FTP und FTPS funktionieren über einen Proxy nur im passiven Modus; WebDAV funktioniert über beide Proxyarten. Jump-Host und Proxy gelten für alle Server des Befehls; bei gespeicherten Servern ersetzen sie den dort gespeicherten Jump-Host und Proxy, die sonst (mit ihren gespeicherten Passwörtern) genutzt werden.

## SCP, Anmeldefragen und zwei Passwörter

SCP-Ziele sehen so aus: `scp://user@host[:port]/pfad`. Stellt ein SSH-Server Anmeldefragen wie nach einem Einmalcode, fragt `hoplix-cli` sie im Terminal ab (Antworten auf geheime Fragen werden nicht angezeigt, die Eingabe ist schon vor dem Erscheinen der Frage verdeckt), weist darauf hin, wenn der Server dieselben Fragen erneut stellt, und bricht mit einer klaren Meldung ab, wenn stdin kein Terminal ist. `--password-env` beantwortet die Frage `Password:` einmal pro Versuch, auch wenn der Server nach einem falschen Code von vorn beginnt, aber nicht mehr, nachdem der Server es abgelehnt hat; ohne `--key`, `--agent` oder `--password-env` beantwortet man im Terminal alle Fragen selbst. Strg+C während einer verdeckten Frage lässt das Terminal, wie es war (die Eingabe ist wieder sichtbar). Nach einem Fehler in den Argumenten gibt `hoplix-cli` die Fehlermeldung und einen Hinweis auf `hoplix-cli help` aus; ein echtes `%` in URLs schreibst du als `%25`. `get --resume` meldet nur die tatsächlich übertragenen Bytes, und `sync --dry-run` in einen noch nicht vorhandenen Ordner sagt, dass er angelegt würde, und listet alles auf, was kopiert würde. Für `get`, `put`, `cp`, `compare` und `sync` zwischen zwei Servern mit unterschiedlichen Passwörtern liest `--to-password-env <Name>` das Passwort des zweiten Ziels (`<to>` bzw. `<b>` bei `compare`); `--password-env` (auch `--from-password-env`), `--key` und `--agent` gelten dann nur für das erste Ziel.

## S3

S3-Ziele schreibst du als `s3://bucket/ordner/datei`; sie brauchen `--access-key <ID>` und `--secret-env <Name>`, die Umgebungsvariable mit dem geheimen Zugriffsschlüssel; `--session-token-env <Name>` fügt ein temporäres Sitzungstoken hinzu. `--endpoint https://host[:port]` wählt einen S3-kompatiblen Server (Standard: Amazon S3 in `--region`, Standard `us-east-1`); `http://host[:port]` wird für lokale Testserver angenommen und gibt eine Warnung aus. `--path-style` setzt den Bucket in den Pfad, was die meisten lokalen Server wie MinIO brauchen. Gespeicherte S3-Server (`site://…`) nutzen ihre gespeicherten Einstellungen und ihr Geheimnis; `--access-key` und `--secret-env` ersetzen sie. Bei `cp`, `sync` und `compare` zwischen S3 und einem anderen Server gilt `--secret-env` für S3 und `--password-env` für den anderen Server; bei gespeicherten Servern gilt eine einzelne der beiden für jeden Server. `chmod` und Änderungszeiten gibt es bei S3 nicht; `sync` und `compare` geben einen Hinweis aus und behandeln eine neuere Datei auf S3 als unverändert, wenn ihre Größe gleich ist.

## find, chmod und stat

`find <Ziel> <Muster> [--depth <n>]` gibt den vollständigen Pfad jedes Namens im Ordner und seinen Unterordnern aus, der das Muster enthält oder, mit `*` und `?`, dazu passt (ohne Rücksicht auf Groß- und Kleinschreibung; das Muster in Anführungszeichen setzen, damit die Shell es nicht auflöst); `--depth 1` durchsucht nur den Ordner selbst. Ordner, die sich nicht lesen lassen, meldet das Werkzeug auf stderr und endet dann mit Code 1. `chmod <Modus> <Ziel>` setzt die Berechtigungen als drei oder vier Oktalziffern (zum Beispiel `644` oder `0755`); mit `-r` auch für alles in einem Ordner (Verknüpfungen werden übersprungen), dann gibt es die Zahl der geänderten Einträge aus. Das klappt mit SFTP, FTP-Servern mit `SITE CHMOD` und lokalen Pfaden unter Linux und macOS; sonst meldet es *not supported here*. `stat` zeigt außerdem Berechtigungen, Besitzer und Gruppe, soweit bekannt, und unter Windows die Attribute schreibgeschützt und versteckt.

## rename

`rename <Ordner> [<Muster>] [--find <Text> [--replace <Text>]] [--dry-run]` benennt die Einträge eines Ordners um wie *Mehrere umbenennen …* in der App: Das Muster setzt jeden Namen aus `[N]` (Name ohne Endung), `[E]` (Endung mit Punkt), `[C]` (Zähler ab 1, in Namensreihenfolge), `[D]` und `[T]` (Änderungsdatum `JJJJ-MM-TT` und Uhrzeit `HH-MM-SS`, in UTC), `[P]` (Ordnername) und `[N1-5]` (Zeichen 1 bis 5 des Namens) zusammen; setze es in Anführungszeichen, damit die Shell die Klammern nicht auswertet. `--find` und `--replace` ersetzen danach Text in jedem Namen, ohne Beachtung der Groß-/Kleinschreibung, mit `*` und `?` als Platzhalter; ohne `--replace` wird der gefundene Text entfernt. Alle Einträge des Ordners sind beteiligt; Namen, die sich nicht ändern, bleiben, wie sie sind. Jede Änderung wird als `alt -> neu` ausgegeben. Wäre ein Name ungültig oder doppelt, werden die Probleme aufgelistet und nichts umbenannt; `--dry-run` gibt nur die Liste aus. Vertauschte Namen werden über einen vorübergehenden Namen umbenannt. Schlägt ein Umbenennen fehl, hält der Befehl an und listet auf, was schon umbenannt wurde.

## compare und sync

`compare <a> <b> [-r]` gibt pro Unterschied eine Zeile aus (`only-first`, `only-second`, `newer-first`, `newer-second`, `size`, `type`, `invalid-name`) und eine Zusammenfassung. `sync <von> <nach> [-r]` kopiert neue und neuere Dateien aus `<von>`, sodass `<nach>` dazu passt, und legt `<nach>` samt fehlender übergeordneter Ordner an, wenn es fehlt; `--mirror` ersetzt auch Dateien, die in `<nach>` neuer sind, `--delete` löscht zusätzlich, was in `<von>` fehlt, `--dry-run` zeigt nur den Plan. Beide kennen `--size-only`, `--skip-hidden` und `--exclude <Muster>` (mehrfach).

## watch

`watch <lokal> <Server> [-r]` hält `<Server>` aktuell wie *Server-Ordner aktuell halten …* in der App und läuft bis Strg+C: Es prüft den lokalen Ordner alle 2 Sekunden (`--interval <Sekunden>`, 1 bis 60), lädt neue und geänderte Dateien hoch, sobald sie sich nicht mehr ändern, und gibt pro Upload eine Zeile aus (`uploaded`, `created` für neue Ordner, `deleted`, `failed`). Ohne `-r` werden nur die Dateien direkt im Ordner beobachtet. `--delete` löscht auch auf dem Server, was lokal gelöscht wird. `--initial-sync` lädt zuerst alles hoch, was lokal neu oder neuer ist, wie *Zuerst alles hochladen, was sich jetzt unterscheidet* in der App; ohne die Option werden nur spätere Änderungen hochgeladen. Wie `sync` legt `watch` den Ordner `<Server>` an, wenn es ihn noch nicht gibt, und legt fehlende Ordner auf dem Server an, bevor es hineinlädt, auch für Ordner, die es lokal schon beim Start gab. `*.tmp`, `~$*` und `.git/` werden ignoriert, außer du gibst eigene `--exclude`-Muster an, die diese ersetzen. Ein fehlgeschlagener Upload wird gemeldet und nach der nächsten Änderung erneut versucht.

## Namen, die sich nicht kopieren lassen

Namen, die ein Server auflistet, die sich auf der anderen Seite aber nicht als einzelner Dateiname verwenden lassen, überspringen `cp -r` und `sync`: ein leerer Name, `.`, `..`, Namen mit `/` und unter Windows Namen mit `\ : * ? " < > |`, Steuerzeichen, einem Punkt oder Leerzeichen am Ende oder einem reservierten Gerätenamen wie `CON` oder `NUL`. Jeder übersprungene Name wird auf stderr gemeldet, die übrigen Dateien werden trotzdem kopiert, und das Werkzeug endet mit Code 1. Außerhalb des Zielordners wird nie etwas geschrieben. Der Wurzelordner eines Servers hat keinen eigenen Namen und wird deshalb in einen Ordner mit dem Namen des Buckets (S3) oder des Hosts kopiert (mit `_Port`, wenn der Port vom Standard abweicht); `cp -r s3://bucket/ backup` legt zum Beispiel `backup/bucket` an. `ls` lässt leere Namen, `.`, `..` und Namen mit `/` weg und meldet sie auf stderr.
