# hoplix-cli

[← Back to the README](../README.md#english) · [Deutsch](cli.de.md)

`hoplix-cli` offers the same operations without a window:

## Examples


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

Saved sites work as targets too, with their saved password or passphrase:

```sh
hoplix-cli sites
hoplix-cli ls "site://Web server/var/www"
hoplix-cli get site://Work%2FBackup/~/backup.tar.gz . --master-password-env HOPLIX_MASTER
hoplix-cli sites export sites.hoplix-sites
hoplix-cli sites export work.hoplix-sites --group Work --include-passwords --password-env EXPORT_PASSWORD
hoplix-cli sites import work.hoplix-sites --password-env EXPORT_PASSWORD --group "From laptop"
```

## Commands and options

Commands: `ls`, `stat`, `get [-r]`, `put [-r]`, `cp [-r]`, `mkdir`, `rm [-r]`, `mv`, `chmod [-r]`, `find`, `rename`, `compare [-r]`, `sync [-r]`, `watch [-r]`, `sites`, `keygen`, `copy-id`. `keygen <file>` creates an Ed25519 key in the OpenSSH format as `<file>` and `<file>.pub` and prints the fingerprint and the public key (never the private key); `--comment` sets the comment (default `user@computer`), `--passphrase-env` encrypts the key with the passphrase from that variable, and existing files are only replaced with `--overwrite`. `copy-id --key <file.pub> <target>` signs in to an `sftp://`, `scp://` or `site://` target once (with `--password-env`, `--agent` or the saved password) and adds the public key to `~/.ssh/authorized_keys` like the app. `-r` copies folders with everything in them; `cp` copies between any two targets, also from one server to another. If the destination is an existing folder, the source is copied into it, otherwise it gets the destination's name. Existing files are overwritten unless you pass `--resume` (complete smaller files, skip equal ones), `--skip-existing` or `--keep-both`. Like the app, `get`, `put` and `cp` keep the modification time of the source where the target can set it. `--retries <n>` (0 to 10, default 3) and `--retry-delay <seconds>` (1 to 60, default 1; each further wait is twice as long) set the retries after a dropped connection. `--limit-download <rate>` and `--limit-upload <rate>` limit the speed, for example `500K` or `2M` (a number without unit means KiB/s, `0` no limit); a copy between two servers is limited by both. These four options work with `get`, `put`, `cp`, `sync` and `watch`. `--verify` (also for `get`, `put`, `cp`, `sync` and `watch`) compares every copied file with its original like the app does and prints one line per file: `verified (SHA-256)`, `size checked (no checksum support)` or `MISMATCH (…)`, which fails the command. The transfer queue and the history are part of the app only. Progress is shown on stderr when it is a terminal. `sites` lists the name and address of every site, without user names. Sites are named by name or by `group/name` (write `/` as `%2F`); `--password-env` or `--key` override the saved secret. With a master password, pass its environment variable with `--master-password-env`. Site targets use the advanced settings of the site (timeouts, keep-alive, FTP mode and encoding), and `sync` runs at most as many transfers in parallel as the sites allow. `sites export <file>` writes all sites, or with `--group <name>` one group, to a file without passwords; `--include-passwords` adds the saved passwords and encrypts the file with the password from the environment variable named by `--password-env`. `sites import <file>` adds the sites to the group `Imported <date>` (date in UTC) or the group given with `--group`; an encrypted file needs `--password-env`. `--folder` still works as the old name of `--group`. Saved passwords in a master password file need `--master-password-env` for both commands. URLs start with `sftp://`, `ftp://`, `ftpes://` (FTPS, explicit TLS), `ftps://` (FTPS, implicit TLS), `davs://` (WebDAV over HTTPS) or `dav://` (WebDAV over unencrypted HTTP); FTP URLs without a user sign in anonymously. For WebDAV the URL path is the full path on the server, for example `davs://user@cloud.example.com/remote.php/dav/files/user/Documents`; site targets use the base path saved with the site. Passwords and passphrases are only read from environment variables whose name you pass, never from the command line. A password in an address (`user:password@host`) is refused before connecting, and error messages about addresses and options do not repeat what you entered as an address or a value; write a `:` in the user name of a target as `%3A`. Unknown server keys and untrusted certificates are refused unless you add `--accept-host-key` (this run) or `--remember-host-key`. `hoplix-cli help` lists all options.

## SSH agent, jump host and proxy

`--agent` signs in with the keys of the running SSH agent (SFTP and SCP): on Windows the OpenSSH agent (`\\.\pipe\openssh-ssh-agent`, or the pipe named in `SSH_AUTH_SOCK`) and Pageant, on Linux the agent in `SSH_AUTH_SOCK`; Hoplix tries every key the agent offers. `--jump user@host[:port]` connects to the SFTP or SCP server through an SSH jump host and signs in there with `--jump-key <file>` (with `--jump-passphrase-env <name>` if the key has a passphrase), `--jump-password-env <name>` or `--jump-agent`; the jump host's server key is checked like any other. `--jump-relay` treats `--jump` as an SSH relay instead: Hoplix signs in to it as `user,target-user@target-host[:port]`, first with the jump sign-in options and then with the password of the target (`--password-env`, otherwise asked on the terminal). `--proxy socks5://host[:port]` (SOCKS5, default port 1080, the proxy resolves host names) or `--proxy http://host[:port]` (HTTP CONNECT, default port 8080) sends the connections through a proxy; add `--proxy-user <name>` and `--proxy-password-env <name>` if it needs a sign-in. FTP and FTPS work through a proxy in passive mode only; WebDAV works through both kinds of proxy. Jump host and proxy apply to every server of the command; for saved sites they replace the jump host and proxy saved with the site, which are used otherwise (with their saved passwords).

## SCP, sign-in questions and two passwords

SCP targets look like `scp://user@host[:port]/path`. If an SSH server asks sign-in questions such as a one-time code, `hoplix-cli` asks them on the terminal (answers to secret questions are not shown, input is hidden before the question appears), says when the server asks the same questions again, and stops with a clear message when stdin is not a terminal. `--password-env` answers the `Password:` question once per attempt, also when the server starts over after a wrong code, but not again once the server rejected it; without `--key`, `--agent` or `--password-env`, a terminal user answers all questions. Ctrl+C during a hidden question leaves the terminal as it was (input shown again). After a mistake in the arguments, `hoplix-cli` prints the error and a pointer to `hoplix-cli help`; write a literal `%` in URLs as `%25`. `get --resume` reports only the bytes that were actually transferred, and `sync --dry-run` into a folder that does not exist yet says that it would be created and lists everything it would copy. For `get`, `put`, `cp`, `compare` and `sync` between two servers with different passwords, `--to-password-env <name>` reads the password of the second target (`<to>`, or `<b>` in `compare`); `--password-env` (also written `--from-password-env`), `--key` and `--agent` then only apply to the first target.

## S3

S3 targets are written `s3://bucket/folder/file` and need `--access-key <id>` and `--secret-env <name>`, the environment variable with the secret access key; `--session-token-env <name>` adds a temporary session token. `--endpoint https://host[:port]` selects an S3-compatible server (default: Amazon S3 in `--region`, default `us-east-1`); `http://host[:port]` is accepted for local test servers and prints a warning. `--path-style` puts the bucket into the path, which most local servers such as MinIO need. Saved S3 sites (`site://…`) use their saved settings and secret; `--access-key` and `--secret-env` replace them. In `cp`, `sync` and `compare` between S3 and another server, `--secret-env` is used for S3 and `--password-env` for the other server; for saved sites, a single one of the two is used for every site. `chmod` and modification times are not available on S3; `sync` and `compare` print a note and treat a newer file on S3 as unchanged if its size is the same.

## find, chmod and stat

`find <target> <pattern> [--depth <n>]` prints the full path of every name in the folder and its subfolders that contains the pattern or, with `*` and `?`, matches it (ignoring case; quote the pattern so the shell does not expand it); `--depth 1` searches only the folder itself. Folders that cannot be read are reported on stderr and make the exit code 1. `chmod <mode> <target>` sets the permissions as three or four octal digits (for example `644` or `0755`); with `-r` also of everything inside a folder (links are skipped), and it prints how many entries changed. It works with SFTP, FTP servers that support `SITE CHMOD`, and local paths on Linux and macOS; elsewhere it reports *not supported here*. `stat` also shows the permissions, owner and group where known, and on Windows the read-only and hidden attributes.

## rename

`rename <folder> [<pattern>] [--find <text> [--replace <text>]] [--dry-run]` renames the entries of a folder like *Rename multiple…* in the app: the pattern builds each name from `[N]` (name without extension), `[E]` (extension with the dot), `[C]` (counter from 1, in name order), `[D]` and `[T]` (modification date `YYYY-MM-DD` and time `HH-MM-SS`, in UTC), `[P]` (folder name) and `[N1-5]` (characters 1 to 5 of the name); quote it so the shell leaves the brackets alone. `--find` and `--replace` then replace text in every name, ignoring case, with `*` and `?` as wildcards; without `--replace` the found text is removed. Every entry of the folder takes part; names that do not change are left alone. Each change is printed as `old -> new`. If any name would be invalid or clash with another one, the problems are listed and nothing is renamed; `--dry-run` only prints the list. Swapped names are renamed through a temporary name. If a rename fails, the command stops and lists what was already renamed.

## compare and sync

`compare <a> <b> [-r]` prints one line per difference (`only-first`, `only-second`, `newer-first`, `newer-second`, `size`, `type`, `invalid-name`, `unreadable` for a subfolder that cannot be listed) and a summary. A subfolder that cannot be read does not stop the comparison; `compare` ends with exit code 1 after its output, `sync` leaves the folder alone, reports it and also ends with exit code 1. `sync <from> <to> [-r]` copies new and newer files from `<from>` so that `<to>` matches it and creates `<to>` with all missing parent folders if it does not exist; `--mirror` also replaces files that are newer in `<to>`, `--delete` additionally deletes what is missing in `<from>`, `--dry-run` only lists the plan. Both take `--size-only`, `--skip-hidden` and `--exclude <pattern>` (several times).

## watch

`watch <local> <remote> [-r]` keeps `<remote>` up to date like *Keep server folder up to date…* in the app and runs until Ctrl+C: it checks the local folder every 2 seconds (`--interval <seconds>`, 1 to 60), uploads new and changed files once they have stopped changing and prints one line per upload (`uploaded`, `created` for new folders, `deleted`, `failed`). Without `-r` only the files directly in the folder are watched. `--delete` also deletes on the server what is deleted locally. `--initial-sync` first uploads everything that is new or newer locally, like *First upload everything that differs now* in the app; without it only later changes are uploaded. Like `sync`, `watch` creates `<remote>` if it does not exist yet, and it creates missing folders on the server before uploading into them, also for folders that already existed locally when watching started. `*.tmp`, `~$*` and `.git/` are ignored unless you give your own `--exclude` patterns, which replace them. A failed upload is reported and tried again after the next change. Uploads still running when you press Ctrl+C are listed as `aborted`, and the exit code is then 1.

## Names that cannot be copied

Names that a server lists but that cannot be used as a single file name on the other side are skipped by `cp -r` and `sync`: an empty name, `.`, `..`, names with `/` and, on Windows, names with `\ : * ? " < > |`, control characters, a trailing dot or space, or a reserved device name such as `CON` or `NUL`. Every skipped name is reported on stderr, the other files are still copied, and the exit code is 1. Nothing is ever written outside the target folder. A server's root folder, which has no name of its own, is copied into a folder named after the bucket (S3) or the host (with `_port` for a port other than the default), for example `cp -r s3://bucket/ backup` creates `backup/bucket`. `ls` leaves out empty names, `.`, `..` and names with `/` and reports them on stderr.
