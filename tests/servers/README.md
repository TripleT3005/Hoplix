# Test servers

Docker containers with every server the ignored integration tests and manual tests of Hoplix need. They form one Docker Compose project, `hoplix-test`, defined in [compose.yaml](compose.yaml), so Docker Desktop shows them as one group. They run on Docker Desktop (Linux containers) or any other Docker host with Compose v2.

| Service | Container | Profile | What it is |
| --- | --- | --- | --- |
| `servers` | `hoplix-test-servers` | `servers` | Built from [Dockerfile](Dockerfile) on `debian:13` with Debian packages only: OpenSSH (SFTP, SCP, keyboard-interactive with TOTP through `libpam-google-authenticator`), vsftpd (FTP, FTPES, FTPS), Apache with `mod_dav` (WebDAV over HTTP and HTTPS) and moto (S3) |
| `nextcloud-apache` | `hoplix-test-nextcloud` | `nextcloud`, `nextcloud-apache` | `nextcloud:stable-apache` with SQLite and HTTPS |
| `nextcloud-fpm` | `hoplix-test-nextcloud-fpm` | `nextcloud`, `nextcloud-nginx` | `nextcloud:stable-fpm` with SQLite |
| `nextcloud-nginx` | `hoplix-test-nextcloud-nginx` | `nextcloud`, `nextcloud-nginx` | `nginx:stable` in front of `nextcloud-fpm`, configured like the [official Nextcloud example](https://docs.nextcloud.com/server/latest/admin_manual/installation/nginx.html) |
| `s3` | `hoplix-test-s3` | `s3` | Garage `v2.1.0` (binary from the official `dxflrs/garage` image on `debian:13`), an S3 server that checks SigV4 signatures |
| `desktop` | `hoplix-test-desktop` | `desktop` | Debian 13 with Xfce over RDP for GUI tests of the Linux build |
| `debian12`, `debian13`, `fedora` | `hoplix-test-debian12`, … | `packages` | Plain `debian:12`, `debian:13` and `fedora:latest` containers that only sleep, for package and build tests with `docker exec` |

All containers are labelled `project=hoplix` and use the network `hoplix-test`. Named volumes get the project prefix, e.g. `hoplix-test_nextcloud-apache-data`.

## Usage

Run the helper from the repository root in Windows PowerShell:

```powershell
.\scripts\test-servers.ps1 start     # build the image if needed, create and start the servers container
.\scripts\test-servers.ps1 env       # set the variables of all existing test.env files in this session
cargo test -p hoplix-core --test sftp --test scp --test keyboard_interactive --test ftp --test restore -- --ignored --test-threads=1
.\scripts\test-servers.ps1 stop      # stop the container, it is kept for the next start
```

`-Profile` selects the containers: `servers` (default), `nextcloud` (both Nextcloud variants), `nextcloud-apache`, `nextcloud-nginx`, `s3`, `desktop`, `packages` or `all`, e.g. `.\scripts\test-servers.ps1 start -Profile nextcloud-nginx`.

Further commands: `status`, `rebuild` (pull the base images, rebuild and recreate the containers with the same credentials and data) and `reset` (remove the containers of the profile, their data volumes and all their generated credentials after a confirmation, then start again with new ones).

The script calls `docker compose --file tests/servers/compose.yaml --profile <profile> up --detach --build --wait <services>`; Compose works directly as well, e.g. `docker compose -f tests/servers/compose.yaml --profile s3 up -d`. It reads the home folder from `HOPLIX_TEST_HOME`, `USERPROFILE` or `HOME`, in this order.

The WebDAV and S3 tests need further containers: `webdav` uses Apache in `servers` (`HOPLIX_TEST_DAV_*`, `HOPLIX_TEST_DAVS_PORT`, `HOPLIX_TEST_TLS_FINGERPRINT`) and both Nextcloud variants (`NEXTCLOUD_*`, `NEXTCLOUD_NGINX_*`), `s3` uses moto in `servers` (`HOPLIX_TEST_S3_*`) and Garage (`HOPLIX_S3_*`):

```powershell
foreach ($name in 'servers', 'nextcloud', 's3') { .\scripts\test-servers.ps1 start -Profile $name }
.\scripts\test-servers.ps1 env
cargo test -p hoplix-core --test webdav --test s3 -- --ignored
```

Add a filter to run only the tests of one server, e.g. `cargo test -p hoplix-core --test webdav -- --ignored nextcloud_with_nginx`. The tests create their own folders (`hoplix-test …`) and remove them when they pass. Wrong passwords are only tried on Apache, because Nextcloud slows down sign-ins after failed attempts.

The FTP tests use plain FTP by default. For the TLS variants set the protocol and port after `env`:

```powershell
$env:HOPLIX_TEST_FTP_PROTOCOL = 'ftpes'                                  # explicit TLS on the FTP port
$env:HOPLIX_TEST_FTP_PROTOCOL = 'ftps'; $env:HOPLIX_TEST_FTP_PORT = $env:HOPLIX_TEST_FTPS_PORT   # implicit TLS
```

## Ports

All ports are published on `127.0.0.1` only. The ports of `servers` use the same number inside the container, so the jump host test can reach the target port from within the container.

| Port | Server |
| --- | --- |
| 2222 | SFTP and SCP, password or key (`demo`) |
| 2223 | SSH with key, then a one-time code by keyboard-interactive |
| 2224 | SSH with password and one-time code by keyboard-interactive |
| 2221 | FTP and FTPES (explicit TLS, optional) |
| 2990 | FTPS (implicit TLS) |
| 40000–40019 | FTP passive data connections (2221: 40000–40009, 2990: 40010–40019) |
| 2280 | WebDAV over HTTP: `/digest` (Digest authentication), `/basic` (Basic authentication) |
| 2443 | WebDAV over HTTPS, same folders |
| 2900 | S3 (moto) over HTTP with the bucket `demo`; use path-style addressing |
| 2380, 2381 | Nextcloud with Apache over HTTP and HTTPS; WebDAV at `/remote.php/dav/files/demo/` |
| 2382, 2383 | Nextcloud with nginx and PHP-FPM over HTTP and HTTPS, same path |
| 2910 | S3 (Garage) over HTTP, region `garage`, bucket `hoplix-test`; use path-style addressing |
| 3390 | RDP to the desktop, user `demo` |

Windows reserves port ranges for Hyper-V and WinNAT, which can change after a restart. If `start` reports that a port is not available, `netsh interface ipv4 show excludedportrange protocol=tcp` shows the reserved ranges.

## Credentials

Nothing secret is part of the repository or the images. On the first start every container generates its credentials into its own folder under `%USERPROFILE%`, which is mounted into the container at `/state`, and reuses them on every later start and after `rebuild`. New ones are only generated when the folder is empty (`reset` empties it).

| Folder | Content |
| --- | --- |
| `.hoplix-test-servers` | `test.env` with all `HOPLIX_TEST_*` variables; client keys `id_ed25519_passphrase` (protected by `HOPLIX_TEST_SFTP_PASSPHRASE`) and `id_ed25519`; `certificate.pem` (FTPS and WebDAV over HTTPS); `fingerprints.txt`; `server` with the server side keys and secrets |
| `.hoplix-test-nextcloud` | `test.env` with `NEXTCLOUD_*` variables (admin and `demo` password, app password of `demo`, URLs); `cert.pem`; `server` with the secrets and the TLS key |
| `.hoplix-test-nextcloud-nginx` | The same for the nginx variant, with `NEXTCLOUD_NGINX_*` variables |
| `.hoplix-test-s3` | `test.env` with `HOPLIX_S3_*` variables (endpoint, region, bucket, access key, secret); `garage.toml` with the RPC secret and admin token |
| `.hoplix-test-desktop` | `demo-password.txt` with the RDP password of `demo`; optional `package` folder (see below) |

The Nextcloud containers create the user `demo` with a random password and an app password for it during installation; the admin user is `admin`. Garage gets a single-node layout, the bucket `hoplix-test` and a key with read, write and owner rights on it.

All of this is for local tests only; the servers are not reachable from other computers. moto accepts any S3 keys, so the generated ones are only there for clients that require some.

## Nextcloud with nginx

The nginx configuration follows the official example for the `fpm` image, including `client_max_body_size` (here 1 GB, like the Apache variant) and `fastcgi_request_buffering on`. PHP-FPM needs a `Content-Length`: with `fastcgi_request_buffering off`, as older examples had it, a PUT with `Transfer-Encoding: chunked` and without `Content-Length` is answered with `201 Created`, but the stored file is empty. With buffering on, nginx receives the whole body first and then passes it on with its length, so interrupted uploads never reach Nextcloud and quota errors (`507`) and size limits (`413`) are reported for the complete request. nginx runs as `www-data`, because some folders of the Nextcloud volume are only readable by that user.

## Desktop

Connect with an RDP client (e.g. `mstsc /v:127.0.0.1:3390`) as `demo` with the password from `demo-password.txt`. To test a Linux build, put `hoplix`, `hoplix-cli`, `hoplix.desktop`, `lang` and `icons` (`icon.svg`, `icon-{16,32,64,128,256}.png`) into `%USERPROFILE%\.hoplix-test-desktop\package` and restart the container; it installs them to `/opt/hoplix` with a menu entry and a desktop icon.

The xrdp login dialog does not always use the keyboard layout of the client: with a German layout, `y` and `z` and most special characters can come out differently. The generated password therefore only uses letters and digits without `y` and `z`, which are the same in both layouts. An older password file can be deleted; a new one is generated on the next start.

## Migration from the standalone containers

Containers created before the Compose project (with `docker run` and the same names) block `start`; the script stops with a message. They can be replaced while keeping all data and credentials. Stop the old containers and rename them, so they stay as a backup:

```powershell
$old = 'hoplix-test-servers', 'hoplix-test-nextcloud', 'hoplix-test-s3', 'hoplix-test-desktop', 'hoplix-test-debian12', 'hoplix-test-debian13', 'hoplix-test-fedora'
docker stop $old
foreach ($name in $old) { docker rename $name "$name-old" }
```

Copy the Nextcloud and Garage volumes and the Apache TLS key into the new places:

```powershell
$compose = 'tests/servers/compose.yaml'
$env:HOPLIX_TEST_HOME = $env:USERPROFILE -replace '\\', '/'
docker compose -f $compose --profile '*' create nextcloud-apache s3
foreach ($pair in @('hoplix-test-nextcloud-data:hoplix-test_nextcloud-apache-data', 'hoplix-test-s3-meta:hoplix-test_s3-meta', 'hoplix-test-s3-data:hoplix-test_s3-data')) {
    $from, $to = $pair -split ':'
    docker run --rm -v "${from}:/from:ro" -v "${to}:/to" debian:13 sh -c 'cp -a /from/. /to/'
}
New-Item -ItemType Directory -Force "$env:USERPROFILE\.hoplix-test-nextcloud\server" | Out-Null
docker cp hoplix-test-nextcloud-old:/etc/apache2/hoplix-ssl/key.pem "$env:USERPROFILE\.hoplix-test-nextcloud\server\tls-key.pem"
docker cp hoplix-test-nextcloud-old:/etc/apache2/hoplix-ssl/cert.pem "$env:USERPROFILE\.hoplix-test-nextcloud\cert.pem"
```

Move a desktop package, if there is one, from `.hoplix-test-desktop\build\pkg` to `.hoplix-test-desktop\package`. Then start everything:

```powershell
.\scripts\test-servers.ps1 start -Profile all
```

What carries over: the credentials of `servers` (same folder), Nextcloud with its users, files, app password and certificate (the passwords are read from the existing `test.env`), Garage with its layout, bucket and key (existing `garage.toml` and `test.env`), and the desktop password. What does not: anything installed by hand inside the old containers, such as Rust or `expect` in the package containers or files in the desktop home folder; install them again. Compose warns once that the network `hoplix-test` was not created by Compose; this is harmless. When everything works, the backups can be removed with `docker rm` for the `-old` containers and `docker volume rm hoplix-test-nextcloud-data hoplix-test-s3-meta hoplix-test-s3-data`.
