use super::*;
use crate::Reason;
use crate::connection::HostAddress;
use crate::test_support::{closed_port, silent_listener, test_password};
use std::sync::atomic::{AtomicBool, Ordering};
use suppaftp::types::Response;

fn names(lines: &[&str], machine_readable: bool) -> Vec<(String, EntryKind, Option<u64>, bool)> {
    lines
        .iter()
        .filter_map(|line| parse_line(line, machine_readable))
        .map(|entry| (entry.name, entry.kind, entry.size, entry.is_link))
        .collect()
}

// Proxies

#[test]
fn active_mode_is_refused_through_a_proxy() {
    let proxy = Proxy {
        kind: crate::ProxyKind::Socks5,
        host: "proxy.test".to_string(),
        port: 1080,
        credentials: None,
    };
    assert!(ensure_passive_mode(None, true).is_ok());
    assert!(ensure_passive_mode(Some(&proxy), false).is_ok());
    let error = ensure_passive_mode(Some(&proxy), true).expect_err("refused");
    assert!(error.detail().contains("socks5://proxy.test:1080"));
}

// Listings

#[test]
fn unix_listings_are_parsed() {
    let lines = [
        "total 24",
        "drwxr-xr-x    2 1000     1000         4096 Mar 15 12:00 photos",
        "-rw-r--r--    1 1000     1000       250000 Mar 03  2025 report 2026.pdf",
        "lrwxrwxrwx    1 0        0              11 Mar 15 12:00 latest -> photos",
        "drwxr-xr-x    3 0        0            4096 Mar 15 12:00 .",
        "drwxr-xr-x    3 0        0            4096 Mar 15 12:00 ..",
    ];
    assert_eq!(
        names(&lines, false),
        [
            ("photos".to_string(), EntryKind::Directory, None, false),
            (
                "report 2026.pdf".to_string(),
                EntryKind::File,
                Some(250_000),
                false
            ),
            ("latest".to_string(), EntryKind::File, None, true),
        ]
    );
}

#[test]
fn listings_give_permissions_and_owners() {
    let details =
        list_details("-rwsr-x---    1 demo     www-data      250 Mar 03  2025 report 2026.pdf")
            .expect("not parsed");
    assert_eq!(
        details,
        UnixDetails {
            name: "report 2026.pdf".to_string(),
            permissions: Some(0o4750),
            owner: Some("demo".to_string()),
            group: Some("www-data".to_string()),
        }
    );
    assert_eq!(
        list_details("11-24-26  09:15AM       <DIR>          Backups"),
        None
    );
    let machine = machine_details(
        " type=file;size=5;UNIX.mode=0640;UNIX.uid=1000;UNIX.gid=1000;UNIX.ownername=ftp; a b.txt",
    );
    assert_eq!(
        machine,
        UnixDetails {
            name: "a b.txt".to_string(),
            permissions: Some(0o640),
            owner: Some("ftp".to_string()),
            group: Some("1000".to_string()),
        }
    );
    assert_eq!(
        machine_details("type=dir;modify=20250101000000; pub").permissions,
        None
    );
}

#[test]
fn listed_entries_carry_permissions_and_owners() {
    let entry = parse_line(
        "-rw-r-----    1 demo     www-data      250 Mar 15 12:00 notes.txt",
        false,
    )
    .expect("not parsed");
    assert_eq!(entry.permissions, Some(0o640));
    assert_eq!(entry.owner.as_deref(), Some("demo"));
    let entry = parse_line(
        "type=file;size=5;modify=20260315120000;UNIX.mode=0755;UNIX.uid=1000; run.sh",
        true,
    )
    .expect("not parsed");
    assert_eq!(entry.permissions, Some(0o755));
    assert_eq!(entry.owner.as_deref(), Some("1000"));
    let entry =
        parse_line("03-15-26  12:00PM                 1536 notes.txt", false).expect("not parsed");
    assert_eq!((entry.permissions, entry.owner), (None, None));
}

#[test]
fn windows_listings_are_parsed() {
    let lines = [
        "11-24-26  09:15AM       <DIR>          Backups",
        "03-03-25  04:30PM                 1536 notes.txt",
    ];
    assert_eq!(
        names(&lines, false),
        [
            ("Backups".to_string(), EntryKind::Directory, None, false),
            ("notes.txt".to_string(), EntryKind::File, Some(1536), false),
        ]
    );
}

#[test]
fn machine_listings_skip_the_current_and_parent_folder() {
    let lines = [
        "type=cdir;modify=20260315120000;perm=flcdmpe; /home/demo",
        "type=pdir;modify=20260315120000;perm=flcdmpe; /home",
        "type=dir;modify=20260315120000;perm=flcdmpe; Projects",
        "type=file;size=642;modify=20260315120000;perm=adfrw; deploy; v2.sh",
    ];
    assert_eq!(
        names(&lines, true),
        [
            ("Projects".to_string(), EntryKind::Directory, None, false),
            (
                "deploy; v2.sh".to_string(),
                EntryKind::File,
                Some(642),
                false
            ),
        ]
    );
}

#[test]
fn machine_listings_keep_symbolic_links() {
    let lines = [
        "modify=20260315120000;perm=adfrw;size=11;type=OS.unix=symlink;UNIX.mode=0777; www",
        "type=OS.unix=slink:/srv/files/report.pdf;size=24;modify=20260315120000; latest; v2.pdf",
        "type=link;modify=20260315120000; current",
        "type=OS.unix=chr-13/29;modify=20260315120000; tty",
        "type=file;size=5;modify=20260315120000; type=OS.unix=symlink",
    ];
    assert_eq!(
        names(&lines, true),
        [
            ("www".to_string(), EntryKind::File, None, true),
            ("latest; v2.pdf".to_string(), EntryKind::File, None, true),
            ("current".to_string(), EntryKind::File, None, true),
            (
                "type=OS.unix=symlink".to_string(),
                EntryKind::File,
                Some(5),
                false
            ),
        ]
    );
    let entry = parse_line(lines[0], true).expect("not parsed");
    assert_eq!(entry.permissions, Some(0o777));
}

// Capabilities

#[test]
fn features_enable_capabilities() {
    let enabled = capabilities(
        ["MLST", "rest", "EPSV", "UTF8", "SIZE", "MFMT"]
            .into_iter()
            .map(|name| (name, None)),
    );
    assert!(
        enabled.mlsd
            && enabled.mlst
            && enabled.rest_stream
            && enabled.epsv
            && enabled.utf8
            && enabled.mfmt
    );
    assert_eq!(
        capabilities([("SIZE", None)].into_iter()),
        Capabilities::default()
    );
}

#[test]
fn hash_features_choose_the_best_command() {
    let found = capabilities(
        [
            ("HASH", Some("SHA-1;SHA-256*;SHA-512;MD5")),
            ("XCRC", None),
            ("XMD5", None),
        ]
        .into_iter(),
    )
    .hashes;
    assert_eq!(
        found.algorithms(),
        [
            HashAlgorithm::Sha256,
            HashAlgorithm::Sha1,
            HashAlgorithm::Md5,
            HashAlgorithm::Crc32
        ]
    );
    assert_eq!(found.command(HashAlgorithm::Md5), Some(HashCommand::Hash));
    assert_eq!(
        found.command(HashAlgorithm::Crc32),
        Some(HashCommand::Legacy("XCRC"))
    );
    let legacy = capabilities([("XSHA256", None), ("XMD5", None)].into_iter()).hashes;
    assert_eq!(
        legacy.command(HashAlgorithm::Sha256),
        Some(HashCommand::Legacy("XSHA256"))
    );
    assert_eq!(legacy.command(HashAlgorithm::Sha1), None);
    let older_name = capabilities([("XSHA", None)].into_iter()).hashes;
    assert_eq!(
        older_name.command(HashAlgorithm::Sha1),
        Some(HashCommand::Legacy("XSHA"))
    );
    let both_names = capabilities([("XSHA1", None), ("xsha", None)].into_iter()).hashes;
    assert_eq!(
        both_names.command(HashAlgorithm::Sha1),
        Some(HashCommand::Legacy("XSHA1"))
    );
    assert!(
        capabilities([("SIZE", None)].into_iter())
            .hashes
            .algorithms()
            .is_empty()
    );
}

#[test]
fn hash_replies_are_parsed() {
    let sha = HashAlgorithm::Sha256.digest(b"abc");
    let hex = crate::key_value::to_hex(&sha);
    assert_eq!(
        parse_hash_reply(
            &format!("213 SHA-256 0-3 {hex} file name.txt\r\n"),
            HashAlgorithm::Sha256
        ),
        Some(sha)
    );
    let md5 = crate::key_value::to_hex(&HashAlgorithm::Md5.digest(b"abc")).to_uppercase();
    assert_eq!(
        parse_hash_reply(&format!("251 {md5}\r\n"), HashAlgorithm::Md5),
        Some(HashAlgorithm::Md5.digest(b"abc"))
    );
    assert_eq!(
        parse_hash_reply("250 CBF43926\r\n", HashAlgorithm::Crc32),
        Some(vec![0xcb, 0xf4, 0x39, 0x26])
    );
    assert_eq!(parse_hash_reply("550 no\r\n", HashAlgorithm::Md5), None);
    assert_eq!(parse_hash_reply("213 short\r\n", HashAlgorithm::Md5), None);
}

#[test]
fn times_format_as_utc_timestamps() {
    let at = |seconds: u64| timestamp(UNIX_EPOCH + Duration::from_secs(seconds));
    assert_eq!(at(0).as_deref(), Some("19700101000000"));
    assert_eq!(at(951_782_400).as_deref(), Some("20000229000000"));
    assert_eq!(at(1_795_000_000).as_deref(), Some("20261118110640"));
    assert_eq!(
        timestamp(UNIX_EPOCH - Duration::from_secs(1)).as_deref(),
        None
    );
}

// Errors

#[test]
fn replies_map_to_error_kinds() {
    let reply = |code: u32, text: &str| {
        FtpError::UnexpectedResponse(Response::new(
            Status::from(code),
            format!("{code} {text}").into_bytes(),
        ))
    };
    let kind = |error: FtpError| ftp_error(&error, "/x").kind();
    assert_eq!(
        kind(reply(550, "No such file or directory")),
        ErrorKind::NotFound
    );
    assert_eq!(
        kind(reply(550, "Permission denied")),
        ErrorKind::PermissionDenied
    );
    assert_eq!(kind(reply(550, "File exists")), ErrorKind::AlreadyExists);
    assert_eq!(
        kind(reply(553, "Could not create file")),
        ErrorKind::PermissionDenied
    );
    assert_eq!(kind(reply(421, "Timeout")), ErrorKind::ConnectionFailed);
    assert_eq!(
        kind(reply(452, "Insufficient storage space")),
        ErrorKind::InsufficientStorage
    );
    assert_eq!(
        kind(reply(552, "Exceeded storage allocation")),
        ErrorKind::InsufficientStorage
    );
    assert_eq!(kind(reply(500, "Unknown command")), ErrorKind::Other);
    assert_eq!(
        kind(FtpError::ConnectionError(io::Error::from(
            io::ErrorKind::ConnectionReset
        ))),
        ErrorKind::ConnectionFailed
    );
    let detail = |error: FtpError| ftp_error(&error, "/x").detail().to_string();
    assert_eq!(
        detail(reply(452, "Quota exceeded")),
        "/x (452 Quota exceeded)"
    );
    assert_eq!(
        detail(FtpError::UnexpectedResponse(Response::new(
            Status::from(552),
            Vec::new()
        ))),
        "/x"
    );
    assert_eq!(detail(reply(550, "No such file or directory")), "/x");
}
// Transfers

struct MockServer {
    port: u16,
    logins: Arc<std::sync::atomic::AtomicUsize>,
    received: Arc<StdMutex<Vec<usize>>>,
}

fn mock_server(transfer_reply: &'static str) -> MockServer {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    let logins = Arc::new(AtomicUsize::new(0));
    let received = Arc::new(StdMutex::new(Vec::new()));
    let (counter, sizes) = (Arc::clone(&logins), Arc::clone(&received));
    std::thread::spawn(move || {
        for socket in listener.incoming().filter_map(std::result::Result::ok) {
            let (counter, sizes) = (Arc::clone(&counter), Arc::clone(&sizes));
            std::thread::spawn(move || {
                let mut writer = socket.try_clone().expect("cloning failed");
                let mut reader = BufReader::new(socket);
                let mut data_listener = None;
                let _ = writer.write_all(
                    b"220 ready
",
                );
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
                    let command = line.trim_end().to_ascii_uppercase();
                    let reply = if command.starts_with("USER") {
                        "331 password
"
                        .to_string()
                    } else if command.starts_with("PASS") {
                        counter.fetch_add(1, Ordering::SeqCst);
                        "230 logged in
"
                        .to_string()
                    } else if command.starts_with("FEAT") {
                        "211-Features:
 EPSV
211 End
"
                        .to_string()
                    } else if command.starts_with("EPSV") {
                        let listener =
                            std::net::TcpListener::bind("127.0.0.1:0").expect("binding failed");
                        let port = listener.local_addr().expect("no address").port();
                        data_listener = Some(listener);
                        format!(
                            "229 passive (|||{port}|)
"
                        )
                    } else if command.starts_with("STOR") {
                        let Some(listener) = data_listener.take() else {
                            break;
                        };
                        let (mut data, _) = listener.accept().expect("accepting failed");
                        let _ = writer.write_all(
                            b"150 send
",
                        );
                        let mut content = Vec::new();
                        let _ = data.read_to_end(&mut content);
                        drop(data);
                        sizes.lock().expect("poisoned").push(content.len());
                        std::thread::sleep(Duration::from_millis(200));
                        transfer_reply.to_string()
                    } else if command.starts_with("QUIT") {
                        let _ = writer.write_all(
                            b"221 bye
",
                        );
                        break;
                    } else {
                        "200 ok
"
                        .to_string()
                    };
                    let _ = writer.write_all(reply.as_bytes());
                    line.clear();
                }
            });
        }
    });
    MockServer {
        port,
        logins,
        received,
    }
}

async fn upload(server: &MockServer, uploads: usize) -> Vec<Result<()>> {
    use tokio::io::AsyncWriteExt;

    let params = ConnectionParams {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".to_string(),
        port: server.port,
        username: "test".to_string(),
        authentication: Authentication::Password(test_password()),
    };
    let certificates = std::env::temp_dir().join("hoplix-mock-certificates");
    let file_system = FtpFileSystem::connect(&params, &certificates, None)
        .await
        .expect("connecting failed");
    let mut results = Vec::new();
    for index in 0..uploads {
        let path = format!("/upload-{index}.bin");
        let mut writer = file_system
            .open_write(&path, 0)
            .await
            .expect("opening failed");
        writer
            .write_all(&vec![7; 256 * 1024])
            .await
            .expect("writing failed");
        results.push(
            writer
                .shutdown()
                .await
                .map_err(|error| Error::from_io(&error, &path)),
        );
    }
    file_system.close().await;
    results
}

#[tokio::test]
async fn finished_uploads_report_the_server_reply_and_reuse_connections() {
    let server = mock_server(
        "226 done
",
    );
    let results = upload(&server, 2).await;
    assert!(
        results.iter().all(std::result::Result::is_ok),
        "{results:?}"
    );
    assert_eq!(*server.received.lock().expect("poisoned"), [256 * 1024; 2]);
    assert_eq!(
        server.logins.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "uploads did not reuse the transfer connection"
    );
}

#[tokio::test]
async fn failed_uploads_are_reported_even_when_the_reply_is_late() {
    let server = mock_server(
        "426 Failure reading network stream.
",
    );
    let results = upload(&server, 1).await;
    assert!(results[0].is_err(), "{results:?}");
}

#[tokio::test]
async fn full_servers_are_reported_as_out_of_space() {
    let server = mock_server("552 Exceeded storage allocation.\r\n");
    let results = upload(&server, 1).await;
    let Err(error) = &results[0] else {
        panic!("upload succeeded");
    };
    assert_eq!(error.kind(), ErrorKind::InsufficientStorage, "{error}");
    assert_eq!(
        error.detail(),
        "/upload-0.bin (552 Exceeded storage allocation.)"
    );
}

// Connection options

struct OptionServer {
    port: u16,
    commands: Arc<StdMutex<Vec<Vec<u8>>>>,
    refuses_logins: Arc<AtomicBool>,
    list_option: Arc<StdMutex<ListOption>>,
}

#[derive(Debug, Clone, Copy)]
enum Noop {
    Answered,
    Unanswered,
    Late(Duration),
}

// How the server answers `LIST -a`: like vsftpd, by refusing the argument, or by taking it for
// the name of a file that does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListOption {
    Listed,
    Refused,
    Empty,
}

const DOT_ENTRIES: &[u8] = b"drwxr-xr-x    2 1000     1000         4096 Mar 15 12:00 .\r\n\
    drwxr-xr-x    3 1000     1000         4096 Mar 15 12:00 ..\r\n";

fn listed(listing: &[u8], argument: &str, option: ListOption) -> Vec<u8> {
    match (argument, option) {
        ("-a", ListOption::Empty) => Vec::new(),
        ("-a", _) => [DOT_ENTRIES, listing].concat(),
        (_, ListOption::Listed) => listing
            .split_inclusive(|byte| *byte == b'\n')
            .filter(|line| {
                let name = line.rsplit(|byte| *byte == b' ').next().unwrap_or_default();
                !name.starts_with(b".")
            })
            .flatten()
            .copied()
            .collect(),
        _ => listing.to_vec(),
    }
}

const SLOW_FOLDER: &str = "/slow";
const NEW_FOLDER: &str = "/new";
const PLAIN_FILE: &str = "/file.txt";
const SLOW_REPLY: Duration = Duration::from_millis(300);

impl OptionServer {
    fn commands(&self) -> Vec<String> {
        self.commands
            .lock()
            .expect("poisoned")
            .iter()
            .map(|line| String::from_utf8_lossy(line).trim_end().to_string())
            // Assert messages print these lines, so the test password must not appear in them.
            .map(|line| {
                if line.to_ascii_uppercase().starts_with("PASS ") {
                    "PASS ***".to_string()
                } else {
                    line
                }
            })
            .collect()
    }

    fn logins(&self) -> usize {
        self.commands()
            .iter()
            .filter(|line| line.starts_with("USER "))
            .count()
    }

    fn raw(&self, prefix: &str) -> Option<Vec<u8>> {
        self.commands
            .lock()
            .expect("poisoned")
            .iter()
            .find(|line| line.starts_with(prefix.as_bytes()))
            .cloned()
    }
}

fn option_server(
    listing: &'static [u8],
    epsv: bool,
    reported: [u8; 4],
    bind: [u8; 4],
) -> OptionServer {
    serve_options(listing, epsv, reported, bind, Noop::Answered)
}

fn serve_options(
    listing: &'static [u8],
    epsv: bool,
    reported: [u8; 4],
    bind: [u8; 4],
    noop: Noop,
) -> OptionServer {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    let commands = Arc::new(StdMutex::new(Vec::new()));
    let log = Arc::clone(&commands);
    let refuses_logins = Arc::new(AtomicBool::new(false));
    let refusing = Arc::clone(&refuses_logins);
    let list_option = Arc::new(StdMutex::new(ListOption::Listed));
    let answer = Arc::clone(&list_option);
    std::thread::spawn(move || {
        for socket in listener.incoming().filter_map(std::result::Result::ok) {
            let log = Arc::clone(&log);
            let refusing = Arc::clone(&refusing);
            let answer = Arc::clone(&answer);
            std::thread::spawn(move || {
                let mut writer = socket.try_clone().expect("cloning failed");
                let mut reader = BufReader::new(socket);
                let mut passive: Option<TcpListener> = None;
                let mut active: Option<SocketAddr> = None;
                let _ = writer.write_all(b"220 ready\r\n");
                let mut line = Vec::new();
                while reader
                    .read_until(b'\n', &mut line)
                    .is_ok_and(|read| read > 0)
                {
                    log.lock().expect("poisoned").push(line.clone());
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    let verb = text
                        .split(' ')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_uppercase();
                    let argument = text
                        .split_once(' ')
                        .map(|(_, rest)| rest.to_string())
                        .unwrap_or_default();
                    let reply = match verb.as_str() {
                        "NOOP" => match noop {
                            Noop::Answered => "200 ok\r\n".to_string(),
                            Noop::Unanswered => {
                                line.clear();
                                continue;
                            }
                            Noop::Late(delay) => {
                                std::thread::sleep(delay);
                                "200 ok\r\n".to_string()
                            }
                        },
                        "USER" if refusing.load(Ordering::SeqCst) => {
                            "530 login refused\r\n".to_string()
                        }
                        "USER" => "331 password\r\n".to_string(),
                        "PASS" => "230 logged in\r\n".to_string(),
                        "FEAT" if epsv => {
                            "211-Features:\r\n EPSV\r\n UTF8\r\n211 End\r\n".to_string()
                        }
                        "FEAT" => "211-Features:\r\n UTF8\r\n211 End\r\n".to_string(),
                        "PWD" => "257 \"/\"\r\n".to_string(),
                        "CWD" if argument == SLOW_FOLDER => {
                            std::thread::sleep(SLOW_REPLY);
                            "250 ok\r\n".to_string()
                        }
                        "CWD" if argument == NEW_FOLDER || argument == PLAIN_FILE => {
                            "550 not a folder\r\n".to_string()
                        }
                        "CWD" => "250 ok\r\n".to_string(),
                        "SIZE" if argument == PLAIN_FILE => "213 5\r\n".to_string(),
                        "SIZE" => "550 not found\r\n".to_string(),
                        "MKD" => format!("257 \"{argument}\" created\r\n"),
                        "EPSV" => {
                            let data = TcpListener::bind("127.0.0.1:0").expect("binding");
                            let data_port = data.local_addr().expect("address").port();
                            passive = Some(data);
                            format!("229 passive (|||{data_port}|)\r\n")
                        }
                        "PASV" => {
                            let data =
                                TcpListener::bind((Ipv4Addr::from(bind), 0)).expect("binding");
                            let data_port = data.local_addr().expect("address").port();
                            passive = Some(data);
                            let [a, b, c, d] = reported;
                            format!(
                                "227 passive ({a},{b},{c},{d},{},{})\r\n",
                                data_port / 256,
                                data_port % 256
                            )
                        }
                        "PORT" => {
                            let numbers: Vec<u8> = argument
                                .split(',')
                                .filter_map(|part| part.trim().parse().ok())
                                .collect();
                            if let [a, b, c, d, high, low] = numbers[..] {
                                let data_port = u16::from(high) * 256 + u16::from(low);
                                active =
                                    Some(SocketAddr::from((Ipv4Addr::new(a, b, c, d), data_port)));
                            }
                            "200 port ok\r\n".to_string()
                        }
                        "LIST"
                            if argument == "-a"
                                && *answer.lock().expect("poisoned") == ListOption::Refused =>
                        {
                            "501 unknown option\r\n".to_string()
                        }
                        "LIST" | "NLST" => {
                            let _ = writer.write_all(b"150 listing\r\n");
                            let data = match passive.take() {
                                Some(listener) => listener.accept().ok().map(|(data, _)| data),
                                None => active
                                    .take()
                                    .and_then(|address| TcpStream::connect(address).ok()),
                            };
                            if let Some(mut data) = data {
                                let option = *answer.lock().expect("poisoned");
                                let _ = data.write_all(&listed(listing, &argument, option));
                            }
                            "226 done\r\n".to_string()
                        }
                        "DELE" => "250 deleted\r\n".to_string(),
                        "RNFR" => "350 ready for the new name\r\n".to_string(),
                        "RNTO" => "250 renamed\r\n".to_string(),
                        "SITE" if argument.contains("refused") => {
                            "550 Permission denied.\r\n".to_string()
                        }
                        "SITE" if argument.contains("unknown") => {
                            "500 Unknown SITE command.\r\n".to_string()
                        }
                        "SITE" => "200 SITE CHMOD command ok.\r\n".to_string(),
                        "QUIT" => {
                            let _ = writer.write_all(b"221 bye\r\n");
                            break;
                        }
                        _ => "200 ok\r\n".to_string(),
                    };
                    let _ = writer.write_all(reply.as_bytes());
                    line.clear();
                }
            });
        }
    });
    OptionServer {
        port,
        commands,
        refuses_logins,
        list_option,
    }
}

async fn connect_to(server: &OptionServer, options: &ConnectionOptions) -> FtpFileSystem {
    let params = ConnectionParams {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".to_string(),
        port: server.port,
        username: "test".to_string(),
        authentication: Authentication::Password(test_password()),
    };
    let certificates = std::env::temp_dir().join("hoplix-mock-certificates");
    FtpFileSystem::connect_via_with(&params, None, options, &certificates, None)
        .await
        .expect("connecting failed")
}

const LINKED_FOLDER: &str = "/www";

fn hash_server(features: &'static str) -> OptionServer {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    let commands = Arc::new(StdMutex::new(Vec::new()));
    let log = Arc::clone(&commands);
    std::thread::spawn(move || {
        for socket in listener.incoming().filter_map(std::result::Result::ok) {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut writer = socket.try_clone().expect("cloning failed");
                let mut reader = BufReader::new(socket);
                let mut selected = HashAlgorithm::Sha1;
                let _ = writer.write_all(b"220 ready\r\n");
                let mut line = Vec::new();
                while reader
                    .read_until(b'\n', &mut line)
                    .is_ok_and(|read| read > 0)
                {
                    log.lock().expect("poisoned").push(line.clone());
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    let (verb, argument) = text.split_once(' ').unwrap_or((&text, ""));
                    let digest = |algorithm: HashAlgorithm| {
                        crate::key_value::to_hex(&algorithm.digest(b"abc"))
                    };
                    let reply = match verb.to_ascii_uppercase().as_str() {
                        "USER" => "331 password\r\n".to_string(),
                        "PASS" => "230 logged in\r\n".to_string(),
                        "FEAT" => format!("211-Features:\r\n{features}211 End\r\n"),
                        "CWD" if argument == LINKED_FOLDER => "250 ok\r\n".to_string(),
                        "CWD" => "550 not a folder\r\n".to_string(),
                        "MLST" => format!(
                            "250-Listing {argument}\r\n \
                             type=OS.unix=symlink;modify=20260315130000; {argument}\r\n\
                             250 End\r\n"
                        ),
                        "SIZE" => "213 3\r\n".to_string(),
                        "MDTM" => "213 20260315130000\r\n".to_string(),
                        "OPTS" if argument.starts_with("HASH ") => {
                            match HashAlgorithm::from_name(&argument[5..]) {
                                Some(algorithm) => {
                                    selected = algorithm;
                                    format!("200 {}\r\n", algorithm.name())
                                }
                                None => "501 unknown\r\n".to_string(),
                            }
                        }
                        "HASH" => format!(
                            "213 {} 0-2 {} {argument}\r\n",
                            selected.name(),
                            digest(selected)
                        ),
                        "XSHA256" => format!("213 {}\r\n", digest(HashAlgorithm::Sha256)),
                        // Only the older name, like servers that announce SHA-1 just as `XSHA`.
                        "XSHA" => format!("213 {}\r\n", digest(HashAlgorithm::Sha1)),
                        "XMD5" => {
                            format!("251 {}\r\n", digest(HashAlgorithm::Md5).to_uppercase())
                        }
                        "XCRC" => format!("250 {}\r\n", digest(HashAlgorithm::Crc32)),
                        "QUIT" => {
                            let _ = writer.write_all(b"221 bye\r\n");
                            break;
                        }
                        _ => "200 ok\r\n".to_string(),
                    };
                    let _ = writer.write_all(reply.as_bytes());
                    line.clear();
                }
            });
        }
    });
    OptionServer {
        port,
        commands,
        refuses_logins: Arc::new(AtomicBool::new(false)),
        list_option: Arc::new(StdMutex::new(ListOption::Listed)),
    }
}

#[tokio::test]
async fn checksums_use_hash_and_fall_back_to_legacy_commands() {
    let server = hash_server(" HASH SHA-1*;SHA-256;MD5\r\n XCRC\r\n");
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert_eq!(
        file_system.checksum_algorithms().await,
        [
            HashAlgorithm::Sha256,
            HashAlgorithm::Sha1,
            HashAlgorithm::Md5,
            HashAlgorithm::Crc32
        ]
    );
    assert_eq!(
        file_system
            .checksum("/data/a b.txt", HashAlgorithm::Sha256)
            .await,
        Ok(HashAlgorithm::Sha256.digest(b"abc"))
    );
    assert_eq!(
        file_system.checksum("/x", HashAlgorithm::Crc32).await,
        Ok(HashAlgorithm::Crc32.digest(b"abc"))
    );
    file_system.close().await;
    let commands = server.commands();
    assert!(
        commands.contains(&"OPTS HASH SHA-256".to_string()),
        "{commands:?}"
    );
    assert!(
        commands.contains(&"HASH /data/a b.txt".to_string()),
        "{commands:?}"
    );
    assert!(commands.contains(&"XCRC /x".to_string()), "{commands:?}");

    let legacy = hash_server(" XSHA256\r\n XMD5\r\n");
    let file_system = connect_to(&legacy, &ConnectionOptions::default()).await;
    assert_eq!(
        file_system.checksum("/x", HashAlgorithm::Md5).await,
        Ok(HashAlgorithm::Md5.digest(b"abc"))
    );
    assert!(
        file_system
            .checksum("/x", HashAlgorithm::Sha1)
            .await
            .is_err()
    );
    file_system.close().await;
    assert!(legacy.commands().contains(&"XMD5 /x".to_string()));
    assert!(
        !legacy
            .commands()
            .iter()
            .any(|line| line.starts_with("OPTS HASH"))
    );
}

#[tokio::test]
async fn checksums_send_the_sha1_command_the_server_announced() {
    let server = hash_server(" XSHA\r\n");
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert_eq!(
        file_system.checksum_algorithms().await,
        [HashAlgorithm::Sha1]
    );
    assert_eq!(
        file_system.checksum("/x", HashAlgorithm::Sha1).await,
        Ok(HashAlgorithm::Sha1.digest(b"abc"))
    );
    file_system.close().await;
    let commands = server.commands();
    assert!(commands.contains(&"XSHA /x".to_string()), "{commands:?}");
}

#[tokio::test]
async fn uploads_verify_with_the_best_shared_algorithm() {
    use crate::Verification;

    let directory = std::env::temp_dir().join(format!("hoplix-ftp-hash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("creating failed");
    let same = directory.join("same.txt");
    let other = directory.join("other.txt");
    std::fs::write(&same, b"abc").expect("writing failed");
    std::fs::write(&other, b"abd").expect("writing failed");
    let (same, other) = (
        same.to_string_lossy().into_owned(),
        other.to_string_lossy().into_owned(),
    );
    let local = crate::LocalFileSystem;
    for (features, expected) in [
        (" HASH SHA-256;MD5\r\n", Some(HashAlgorithm::Sha256)),
        (" XMD5\r\n", Some(HashAlgorithm::Md5)),
        (" XCRC\r\n", Some(HashAlgorithm::Crc32)),
        (" UTF8\r\n", None),
    ] {
        let server = hash_server(features);
        let remote = connect_to(&server, &ConnectionOptions::default()).await;
        let result = crate::verify_copy(&local, &same, &remote, "/same.txt", 3).await;
        let wanted = expected.map_or(Verification::SizeChecked, Verification::Matched);
        assert_eq!(result, Ok(wanted), "{features:?}");
        let result = crate::verify_copy(&local, &other, &remote, "/other.txt", 3).await;
        let wanted = expected.map_or(Verification::SizeChecked, |algorithm| {
            Verification::Mismatch(Some(algorithm))
        });
        assert_eq!(result, Ok(wanted), "{features:?}");
        remote.close().await;
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];
const LISTING: &[u8] =
    b"-rw-r--r--    1 1000     1000            5 Mar 15 12:00 caf\xe9 \x80.txt\r\n";

#[tokio::test]
async fn permissions_are_changed_with_site_chmod() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert!(file_system.can_set_permissions());
    file_system
        .set_permissions("/www/index.html", 0o644)
        .await
        .expect("changing failed");
    let error = file_system
        .set_permissions("/refused", 0o4755)
        .await
        .expect_err("refusal ignored");
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    let error = file_system
        .set_permissions("/unknown", 0o600)
        .await
        .expect_err("unknown command ignored");
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(error.detail().contains("Unknown SITE command"), "{error:?}");
    file_system.close().await;
    let commands = server.commands();
    for expected in [
        "SITE CHMOD 644 /www/index.html",
        "SITE CHMOD 4755 /refused",
        "SITE CHMOD 600 /unknown",
    ] {
        assert!(commands.iter().any(|line| line == expected), "{commands:?}");
    }
}

const LOWER_CASE_LISTING: &[u8] =
    b"-rw-r--r--    1 1000     1000            5 Mar 15 12:00 a.txt\r\n";
const BOTH_CASES_LISTING: &[u8] =
    b"-rw-r--r--    1 1000     1000            5 Mar 15 12:00 a.txt\r\n\
    -rw-r--r--    1 1000     1000            5 Mar 15 12:00 A.txt\r\n";

#[tokio::test]
async fn renames_in_case_only_pass_servers_that_ignore_case() {
    let server = option_server(LOWER_CASE_LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    file_system
        .rename("/data/a.txt", "/data/A.txt")
        .await
        .expect("renaming failed");
    let error = file_system
        .rename("/data/a.txt", "/data/b.txt")
        .await
        .expect_err("existing target replaced");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    file_system.close().await;
    let commands = server.commands();
    assert!(
        commands.iter().any(|line| line == "RNTO /data/A.txt"),
        "{commands:?}"
    );
    assert!(
        !commands.iter().any(|line| line == "RNTO /data/b.txt"),
        "{commands:?}"
    );

    let server = option_server(BOTH_CASES_LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let error = file_system
        .rename("/data/a.txt", "/data/A.txt")
        .await
        .expect_err("existing target replaced");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    file_system.close().await;
    assert!(
        !server
            .commands()
            .iter()
            .any(|line| line.starts_with("RNFR"))
    );
}

#[tokio::test]
async fn properties_read_the_listing_of_the_parent() {
    let server = option_server(LISTING_WITH_OWNER, false, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let properties = file_system
        .properties("/data/notes.txt")
        .await
        .expect("properties failed");
    assert_eq!(properties.permissions, Some(0o640));
    assert_eq!(properties.owner.as_deref(), Some("demo"));
    assert_eq!(properties.group.as_deref(), Some("staff"));
    file_system.close().await;
}

const DEMO_TIME: u64 = 1_773_579_600;

#[tokio::test]
async fn properties_without_mlst_read_the_time_with_mdtm() {
    let server = hash_server(" SIZE\r\n MDTM\r\n");
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let properties = file_system
        .properties("/data/notes.txt")
        .await
        .expect("properties failed");
    assert_eq!(
        properties.entry.modified,
        Some(UNIX_EPOCH + Duration::from_secs(DEMO_TIME))
    );
    file_system.close().await;
    assert!(
        server
            .commands()
            .contains(&"MDTM /data/notes.txt".to_string())
    );
}

#[tokio::test]
async fn symbolic_links_are_found_with_mlst() {
    let server = hash_server(" MLST type*;size*;modify*;\r\n");
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let folder = file_system
        .metadata(LINKED_FOLDER)
        .await
        .expect("the link to a folder was not found");
    assert!(folder.is_directory() && folder.is_link, "{folder:?}");
    let file = file_system
        .metadata("/latest.pdf")
        .await
        .expect("the link to a file was not found");
    assert_eq!(
        (file.kind, file.size, file.is_link),
        (EntryKind::File, None, true)
    );
    let error = file_system
        .rename("/report.pdf", "/latest.pdf")
        .await
        .expect_err("the link was taken for a free name");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    file_system.close().await;
}

#[test]
fn mdtm_replies_are_parsed() {
    let expected = Some(UNIX_EPOCH + Duration::from_secs(DEMO_TIME));
    assert_eq!(parse_mdtm_reply("213 20260315130000\r\n"), expected);
    assert_eq!(parse_mdtm_reply("213 20260315130000.250"), expected);
    for reply in ["550 not found", "213 2026031513", "213 2026031513000x", ""] {
        assert_eq!(parse_mdtm_reply(reply), None, "{reply:?}");
    }
}

const LISTING_WITH_OWNER: &[u8] =
    b"-rw-r-----    1 demo     staff           5 Mar 15 12:00 notes.txt\r\n";

#[tokio::test]
async fn active_mode_sends_port_and_receives_the_listing() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let options = ConnectionOptions {
        ftp_mode: FtpMode::Active,
        ..ConnectionOptions::default()
    };
    let file_system = connect_to(&server, &options).await;
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries.len(), 1);
    file_system.close().await;
    let commands = server.commands();
    assert!(
        commands
            .iter()
            .any(|line| line.starts_with("PORT 127,0,0,1,")),
        "{commands:?}"
    );
    assert!(!commands.iter().any(|line| line == "EPSV" || line == "PASV"));
}

#[tokio::test]
async fn passive_mode_uses_the_server_address_unless_told_otherwise() {
    let private = [10, 255, 255, 1];
    let server = option_server(LISTING, true, private, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert_eq!(
        file_system.list("/").await.expect("listing failed").len(),
        1
    );
    file_system.close().await;
    assert!(server.commands().iter().any(|line| line == "EPSV"));

    let server = option_server(LISTING, false, private, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert_eq!(
        file_system.list("/").await.expect("listing failed").len(),
        1
    );
    file_system.close().await;
    assert!(server.commands().iter().any(|line| line == "PASV"));

    let options = ConnectionOptions {
        ftp_external_ip: false,
        ..ConnectionOptions::default()
    };
    let other = [127, 0, 0, 2];
    let server = option_server(LISTING, true, other, other);
    let file_system = connect_to(&server, &options).await;
    assert_eq!(
        file_system.list("/").await.expect("listing failed").len(),
        1
    );
    file_system.close().await;
    let commands = server.commands();
    assert!(commands.iter().any(|line| line == "PASV"), "{commands:?}");
    assert!(!commands.iter().any(|line| line == "EPSV"));
}

#[test]
fn data_modes_follow_the_options() {
    let with_epsv = Capabilities {
        epsv: true,
        ..Capabilities::default()
    };
    let default = ConnectionOptions::default();
    assert_eq!(data_mode(&default, with_epsv), Mode::ExtendedPassive);
    assert_eq!(data_mode(&default, Capabilities::default()), Mode::Passive);
    let reported = ConnectionOptions {
        ftp_external_ip: false,
        ..ConnectionOptions::default()
    };
    assert_eq!(data_mode(&reported, with_epsv), Mode::Passive);
    let active = ConnectionOptions {
        ftp_mode: FtpMode::Active,
        ..ConnectionOptions::default()
    };
    assert_eq!(data_mode(&active, with_epsv), Mode::Active);
}

#[tokio::test]
async fn windows_1252_names_are_decoded_and_sent_as_bytes() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let options = ConnectionOptions {
        ftp_encoding: FileNameEncoding::Windows1252,
        ..ConnectionOptions::default()
    };
    let file_system = connect_to(&server, &options).await;
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries[0].name, "café €.txt");
    file_system
        .remove_file("/café €.txt")
        .await
        .expect("deleting failed");
    let error = file_system
        .remove_file("/日本.txt")
        .await
        .expect_err("unencodable names must fail");
    assert_eq!(error.kind(), ErrorKind::Other);
    assert!(file_system.home().await.is_ok());
    file_system.close().await;
    assert_eq!(
        server.raw("DELE").as_deref(),
        Some(&b"DELE /caf\xe9 \x80.txt\r\n"[..])
    );
    let commands = server.commands();
    assert!(!commands.iter().any(|line| line.starts_with("OPTS UTF8")));
    assert_eq!(
        commands
            .iter()
            .filter(|line| line.starts_with("DELE"))
            .count(),
        1
    );
}

#[tokio::test]
async fn utf8_stays_the_default() {
    let server = option_server(
        "-rw-r--r--    1 1000     1000            5 Mar 15 12:00 café.txt\r\n".as_bytes(),
        true,
        LOOPBACK,
        LOOPBACK,
    );
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries[0].name, "café.txt");
    file_system.close().await;
    assert!(server.commands().iter().any(|line| line == "OPTS UTF8 ON"));
}

#[tokio::test]
async fn idle_connections_send_noop_keepalives() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let options = ConnectionOptions {
        keepalive_interval: Some(Duration::from_millis(200)),
        ..ConnectionOptions::default()
    };
    let file_system = connect_to(&server, &options).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let noops = server
        .commands()
        .iter()
        .filter(|line| *line == "NOOP")
        .count();
    assert!(noops >= 2, "{:?}", server.commands());
    file_system.close().await;

    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!server.commands().iter().any(|line| line == "NOOP"));
    file_system.close().await;
}

#[tokio::test]
async fn unanswered_keepalives_lead_to_a_new_connection() {
    let server = serve_options(LISTING, true, LOOPBACK, LOOPBACK, Noop::Unanswered);
    let options = ConnectionOptions {
        connect_timeout: Some(Duration::from_millis(500)),
        keepalive_interval: Some(Duration::from_millis(100)),
        ..ConnectionOptions::default()
    };
    let file_system = connect_to(&server, &options).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !server.commands().iter().any(|line| line == "NOOP") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("no keepalive was sent");
    let entries = tokio::time::timeout(Duration::from_secs(10), file_system.list("/"))
        .await
        .expect("the listing waited for the unanswered keepalive")
        .expect("listing failed");
    assert_eq!(entries.len(), 1);
    assert!(server.logins() >= 2, "{:?}", server.commands());
    file_system.close().await;
}

#[tokio::test]
async fn existing_folders_are_looked_up_once() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert_eq!(file_system.ensure_directory("/existing").await, Ok(false));
    assert_eq!(file_system.ensure_directory(NEW_FOLDER).await, Ok(true));
    let error = file_system
        .ensure_directory(PLAIN_FILE)
        .await
        .expect_err("a file was taken for a folder");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    file_system.close().await;
    let commands = server.commands();
    let count = |expected: &str| commands.iter().filter(|line| *line == expected).count();
    assert_eq!(count("CWD /existing"), 1, "{commands:?}");
    assert_eq!(count("MKD /existing"), 0, "{commands:?}");
    assert_eq!(count("CWD /new"), 1, "{commands:?}");
    assert_eq!(count("MKD /new"), 1, "{commands:?}");
    assert_eq!(count("MKD /file.txt"), 0, "{commands:?}");
}

#[tokio::test]
async fn cancelled_commands_lead_to_a_new_connection() {
    let server = option_server(LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let cancelled = tokio::time::timeout(SLOW_REPLY / 3, file_system.list(SLOW_FOLDER)).await;
    assert!(cancelled.is_err(), "the slow listing was not cancelled");
    tokio::time::sleep(SLOW_REPLY * 2).await;
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries.len(), 1);
    assert_eq!(server.logins(), 2, "{:?}", server.commands());
    file_system.close().await;
}

#[tokio::test]
async fn late_keepalive_replies_are_not_taken_for_later_replies() {
    let late = Duration::from_millis(1500);
    let server = serve_options(LISTING, true, LOOPBACK, LOOPBACK, Noop::Late(late));
    let options = ConnectionOptions {
        connect_timeout: Some(Duration::from_millis(500)),
        ..ConnectionOptions::default()
    };
    let file_system = connect_to(&server, &options).await;
    file_system.control.lock().await.last_used = Instant::now()
        .checked_sub(KEEPALIVE_AFTER)
        .expect("the clock starts too late");
    server.refuses_logins.store(true, Ordering::SeqCst);
    let error = file_system
        .list("/")
        .await
        .expect_err("the refused login was not reported");
    assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
    server.refuses_logins.store(false, Ordering::SeqCst);
    tokio::time::sleep(late).await;
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries.len(), 1);
    assert_eq!(server.logins(), 3, "{:?}", server.commands());
    file_system.close().await;
}

// Names that start with a dot

const DOT_FILE_LISTING: &[u8] =
    b"-rw-r--r--    1 1000     1000           20 Mar 15 12:00 .htaccess\r\n\
    -rw-r--r--    1 1000     1000            5 Mar 15 12:00 index.html\r\n";

fn list_commands(server: &OptionServer) -> Vec<String> {
    server
        .commands()
        .into_iter()
        .filter(|line| line.starts_with("LIST"))
        .collect()
}

#[tokio::test]
async fn listings_include_names_that_start_with_a_dot() {
    let server = option_server(DOT_FILE_LISTING, true, LOOPBACK, LOOPBACK);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let names: Vec<String> = file_system
        .list("/www")
        .await
        .expect("listing failed")
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, [".htaccess", "index.html"]);
    let properties = file_system
        .properties("/www/.htaccess")
        .await
        .expect("properties failed");
    assert_eq!(properties.permissions, Some(0o644));
    file_system.close().await;
    assert_eq!(list_commands(&server), ["LIST -a", "LIST -a"]);
}

#[tokio::test]
async fn servers_that_do_not_take_list_options_get_the_plain_listing() {
    for option in [ListOption::Refused, ListOption::Empty] {
        let server = option_server(DOT_FILE_LISTING, true, LOOPBACK, LOOPBACK);
        *server.list_option.lock().expect("poisoned") = option;
        let file_system = connect_to(&server, &ConnectionOptions::default()).await;
        for _ in 0..2 {
            let entries = file_system.list("/www").await.expect("listing failed");
            assert_eq!(entries.len(), 2, "{option:?}");
        }
        file_system.close().await;
        assert_eq!(
            list_commands(&server),
            ["LIST -a", "LIST", "LIST"],
            "{option:?}"
        );
    }
}

#[tokio::test]
async fn empty_folders_do_not_decide_about_list_options() {
    let server = option_server(b"", true, LOOPBACK, LOOPBACK);
    *server.list_option.lock().expect("poisoned") = ListOption::Empty;
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    for _ in 0..2 {
        let entries = file_system.list("/empty").await.expect("listing failed");
        assert!(entries.is_empty());
    }
    file_system.close().await;
    assert_eq!(
        list_commands(&server),
        ["LIST -a", "LIST", "LIST -a", "LIST"]
    );
}

// Resuming

// Whether the server resumes everything, refuses `REST` like servers without it, or refuses to
// resume uploads like ProFTPD without `AllowStoreRestart`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    Accepted,
    RestRefused,
    UploadsRefused,
}

const RESUMED_FILE: &[u8] = b"hello there";

fn resume_server(resume: Resume) -> OptionServer {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    let commands = Arc::new(StdMutex::new(Vec::new()));
    let log = Arc::clone(&commands);
    std::thread::spawn(move || {
        for socket in listener.incoming().filter_map(std::result::Result::ok) {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut writer = socket.try_clone().expect("cloning failed");
                let mut reader = BufReader::new(socket);
                let mut passive: Option<TcpListener> = None;
                let mut restart = 0;
                let _ = writer.write_all(b"220 ready\r\n");
                let mut line = Vec::new();
                while reader
                    .read_until(b'\n', &mut line)
                    .is_ok_and(|read| read > 0)
                {
                    log.lock().expect("poisoned").push(line.clone());
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    let (verb, argument) = text.split_once(' ').unwrap_or((&text, ""));
                    let verb = verb.to_ascii_uppercase();
                    let reply = match verb.as_str() {
                        "USER" => "331 password\r\n".to_string(),
                        "PASS" => "230 logged in\r\n".to_string(),
                        "FEAT" => {
                            "211-Features:\r\n EPSV\r\n REST STREAM\r\n211 End\r\n".to_string()
                        }
                        "EPSV" => {
                            let data = TcpListener::bind("127.0.0.1:0").expect("binding");
                            let data_port = data.local_addr().expect("address").port();
                            passive = Some(data);
                            format!("229 passive (|||{data_port}|)\r\n")
                        }
                        "REST" if resume == Resume::RestRefused => {
                            "502 REST not implemented\r\n".to_string()
                        }
                        "REST" => {
                            restart = argument.parse().unwrap_or(0);
                            format!("350 Restarting at {argument}\r\n")
                        }
                        "RETR" => {
                            let start = std::mem::take(&mut restart).min(RESUMED_FILE.len());
                            let _ = writer.write_all(b"150 sending\r\n");
                            if let Some((mut data, _)) =
                                passive.take().and_then(|data| data.accept().ok())
                            {
                                let _ = data.write_all(&RESUMED_FILE[start..]);
                            }
                            "226 done\r\n".to_string()
                        }
                        "STOR" | "APPE" => {
                            let resumed = std::mem::take(&mut restart) > 0 || verb == "APPE";
                            if resume == Resume::UploadsRefused && resumed {
                                format!(
                                    "451 {argument}: Append/Restart not permitted, try again\r\n"
                                )
                            } else {
                                let _ = writer.write_all(b"150 receiving\r\n");
                                if let Some((mut data, _)) =
                                    passive.take().and_then(|data| data.accept().ok())
                                {
                                    let _ = data.read_to_end(&mut Vec::new());
                                }
                                "226 done\r\n".to_string()
                            }
                        }
                        "QUIT" => {
                            let _ = writer.write_all(b"221 bye\r\n");
                            break;
                        }
                        _ => "200 ok\r\n".to_string(),
                    };
                    let _ = writer.write_all(reply.as_bytes());
                    line.clear();
                }
            });
        }
    });
    OptionServer {
        port,
        commands,
        refuses_logins: Arc::new(AtomicBool::new(false)),
        list_option: Arc::new(StdMutex::new(ListOption::Listed)),
    }
}

async fn read_from(file_system: &FtpFileSystem, path: &str, offset: u64) -> io::Result<Vec<u8>> {
    let mut reader = file_system
        .open_read(path, offset)
        .await
        .expect("opening failed");
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.map(|_| content)
}

fn count(server: &OptionServer, prefix: &str) -> usize {
    server
        .commands()
        .iter()
        .filter(|line| line.starts_with(prefix))
        .count()
}

#[tokio::test]
async fn downloads_resume_on_servers_that_refuse_rest() {
    for resume in [Resume::Accepted, Resume::RestRefused] {
        let server = resume_server(resume);
        let file_system = connect_to(&server, &ConnectionOptions::default()).await;
        let content = read_from(&file_system, "/file.bin", 6)
            .await
            .expect("reading failed");
        assert_eq!(content, b"there", "{resume:?}");
        file_system.close().await;
        assert_eq!(count(&server, "REST 6"), 1, "{resume:?}");
        assert_eq!(count(&server, "RETR /file.bin"), 1, "{resume:?}");
    }
    let server = resume_server(Resume::RestRefused);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    let error = read_from(&file_system, "/file.bin", 20)
        .await
        .expect_err("a file shorter than the offset was taken as complete");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    file_system.close().await;
}

#[tokio::test]
async fn uploads_start_over_on_servers_that_do_not_resume_them() {
    use tokio::io::AsyncWriteExt;

    async fn upload(file_system: &FtpFileSystem, offset: u64) -> Result<()> {
        let mut writer = file_system.open_write("/upload.bin", offset).await?;
        writer
            .write_all(&RESUMED_FILE[usize::try_from(offset).expect("offset")..])
            .await
            .expect("writing failed");
        writer
            .shutdown()
            .await
            .map_err(|error| Error::from_io(&error, "/upload.bin"))
    }

    let server = resume_server(Resume::Accepted);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    upload(&file_system, 6).await.expect("resuming failed");
    assert!(file_system.can_append());
    file_system.close().await;

    let server = resume_server(Resume::UploadsRefused);
    let file_system = connect_to(&server, &ConnectionOptions::default()).await;
    assert!(file_system.can_append());
    let error = upload(&file_system, 6)
        .await
        .expect_err("the refused resume was not reported");
    assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
    assert!(
        error.detail().contains("Append/Restart not permitted"),
        "{error}"
    );
    assert!(!file_system.can_append());
    upload(&file_system, 0).await.expect("starting over failed");
    file_system.close().await;
    assert_eq!(count(&server, "REST 6"), 1);
    assert_eq!(count(&server, "STOR /upload.bin"), 2);
}

// Timeouts

const HANGING_FOLDER: &str = "/hanging";
const STALLED_FOLDER: &str = "/stalled";
const ENDLESS_FOLDER: &str = "/endless";
const STALLED_FILE: &str = "/stalled.bin";
const STEADY_FILE: &str = "/steady.bin";
const STEADY_CHUNK: &[u8] = b"slow ";
const STEADY_CHUNKS: usize = 4;
const TEST_TIMEOUT: Duration = Duration::from_secs(1);
const STEADY_PAUSE: Duration = Duration::from_millis(400);
const STALL: Duration = Duration::from_secs(5);
const ENDLESS_LINE: &[u8] =
    b"-rw-r--r--    1 1000     1000            5 Mar 15 12:00 again.txt\r\n";

// A server that leaves a command unanswered, stops sending in the middle of a listing or a
// download, sends a listing without end, or sends a download slowly but steadily.
fn stalling_server() -> OptionServer {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("binding failed");
    let port = listener.local_addr().expect("no address").port();
    let commands = Arc::new(StdMutex::new(Vec::new()));
    let log = Arc::clone(&commands);
    std::thread::spawn(move || {
        for socket in listener.incoming().filter_map(std::result::Result::ok) {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut writer = socket.try_clone().expect("cloning failed");
                let mut reader = BufReader::new(socket);
                let mut passive: Option<TcpListener> = None;
                let mut folder = String::from("/");
                let _ = writer.write_all(b"220 ready\r\n");
                let mut line = Vec::new();
                while reader
                    .read_until(b'\n', &mut line)
                    .is_ok_and(|read| read > 0)
                {
                    log.lock().expect("poisoned").push(line.clone());
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    let (verb, argument) = text.split_once(' ').unwrap_or((&text, ""));
                    let reply = match verb.to_ascii_uppercase().as_str() {
                        "USER" => "331 password\r\n".to_string(),
                        "PASS" => "230 logged in\r\n".to_string(),
                        "FEAT" => "211-Features:\r\n EPSV\r\n211 End\r\n".to_string(),
                        "EPSV" => {
                            let data = TcpListener::bind("127.0.0.1:0").expect("binding");
                            let data_port = data.local_addr().expect("address").port();
                            passive = Some(data);
                            format!("229 passive (|||{data_port}|)\r\n")
                        }
                        "CWD" if argument == HANGING_FOLDER => {
                            line.clear();
                            continue;
                        }
                        "CWD" => {
                            argument.clone_into(&mut folder);
                            "250 ok\r\n".to_string()
                        }
                        "LIST" | "RETR" => {
                            let _ = writer.write_all(b"150 sending\r\n");
                            let target = if verb == "LIST" {
                                folder.as_str()
                            } else {
                                argument
                            };
                            if let Some((mut data, _)) =
                                passive.take().and_then(|data| data.accept().ok())
                            {
                                match target {
                                    STALLED_FOLDER | STALLED_FILE => {
                                        let _ = data.write_all(b"part");
                                        std::thread::sleep(STALL);
                                    }
                                    ENDLESS_FOLDER => {
                                        let block = ENDLESS_LINE.repeat(1024);
                                        while data.write_all(&block).is_ok() {}
                                    }
                                    STEADY_FILE => {
                                        for _ in 0..STEADY_CHUNKS {
                                            let _ = data.write_all(STEADY_CHUNK);
                                            std::thread::sleep(STEADY_PAUSE);
                                        }
                                    }
                                    _ => {
                                        let _ = data.write_all(LISTING);
                                    }
                                }
                            }
                            "226 done\r\n".to_string()
                        }
                        "QUIT" => {
                            let _ = writer.write_all(b"221 bye\r\n");
                            break;
                        }
                        _ => "200 ok\r\n".to_string(),
                    };
                    let _ = writer.write_all(reply.as_bytes());
                    line.clear();
                }
            });
        }
    });
    OptionServer {
        port,
        commands,
        refuses_logins: Arc::new(AtomicBool::new(false)),
        list_option: Arc::new(StdMutex::new(ListOption::Listed)),
    }
}

async fn connect_with_timeout(server: &OptionServer) -> FtpFileSystem {
    let options = ConnectionOptions {
        connect_timeout: Some(TEST_TIMEOUT),
        ..ConnectionOptions::default()
    };
    connect_to(server, &options).await
}

#[tokio::test]
async fn unanswered_commands_lead_to_a_new_connection() {
    let server = stalling_server();
    let file_system = connect_with_timeout(&server).await;
    let error = tokio::time::timeout(TEST_TIMEOUT * 10, file_system.list(HANGING_FOLDER))
        .await
        .expect("the unanswered command was waited for without end")
        .expect_err("the unanswered command succeeded");
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed, "{error}");
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries.len(), 1);
    assert_eq!(server.logins(), 2, "{:?}", server.commands());
    file_system.close().await;
}

#[tokio::test]
async fn stalled_and_endless_listings_fail_and_the_connection_recovers() {
    let server = stalling_server();
    let file_system = connect_with_timeout(&server).await;
    let error = tokio::time::timeout(TEST_TIMEOUT * 10, file_system.list(STALLED_FOLDER))
        .await
        .expect("the stalled listing was waited for without end")
        .expect_err("the stalled listing succeeded");
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed, "{error}");
    let error = tokio::time::timeout(TEST_TIMEOUT * 60, file_system.list(ENDLESS_FOLDER))
        .await
        .expect("the endless listing was read without end")
        .expect_err("the endless listing succeeded");
    assert_eq!(error.kind(), ErrorKind::Other, "{error}");
    assert!(error.detail().contains("larger than 64 MiB"), "{error}");
    let entries = file_system.list("/").await.expect("listing failed");
    assert_eq!(entries.len(), 1);
    assert_eq!(server.logins(), 3, "{:?}", server.commands());
    file_system.close().await;
}

#[tokio::test]
async fn stalled_downloads_fail_while_slow_ones_go_on() {
    let server = stalling_server();
    let file_system = connect_with_timeout(&server).await;
    let content = read_from(&file_system, STEADY_FILE, 0)
        .await
        .expect("the slow download was cut off");
    assert_eq!(content, STEADY_CHUNK.repeat(STEADY_CHUNKS));
    let error = tokio::time::timeout(TEST_TIMEOUT * 10, read_from(&file_system, STALLED_FILE, 0))
        .await
        .expect("the stalled download was waited for without end")
        .expect_err("the stalled download succeeded");
    let error = Error::from_io(&error, STALLED_FILE);
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed, "{error}");
    file_system.close().await;
}

// Failed connections

const SHORT: Option<Duration> = Some(Duration::from_millis(300));

// Windows only gives up on a refused connection after about two seconds.
async fn failed_connect(port: u16, proxy: Option<&Proxy>, timeout: Option<Duration>) -> Error {
    let params = ConnectionParams {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".to_string(),
        port,
        username: "test".to_string(),
        authentication: Authentication::Password(test_password()),
    };
    let options = ConnectionOptions {
        connect_timeout: timeout,
        ..ConnectionOptions::default()
    };
    let certificates = std::env::temp_dir().join("hoplix-mock-certificates");
    let attempt = FtpFileSystem::connect_via_with(&params, proxy, &options, &certificates, None);
    match tokio::time::timeout(Duration::from_secs(30), attempt)
        .await
        .expect("the connection attempt did not end")
    {
        Ok(_) => panic!("connected to port {port}"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn refused_connections_name_the_address() {
    let port = closed_port();
    let error = failed_connect(port, None, None).await;
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
    assert_eq!(error.reason(), Some(Reason::Refused), "{error}");
    assert_eq!(error.address(), Some(&HostAddress::new("127.0.0.1", port)));
}

#[tokio::test]
async fn servers_that_never_greet_time_out_with_their_address() {
    let (_listener, port) = silent_listener();
    let error = failed_connect(port, None, SHORT).await;
    assert_eq!(error.reason(), Some(Reason::TimedOut), "{error}");
    assert_eq!(error.address(), Some(&HostAddress::new("127.0.0.1", port)));
    assert_eq!(error.hop(), None);
}

#[tokio::test]
async fn timeouts_through_a_silent_proxy_name_the_proxy() {
    let (_listener, port) = silent_listener();
    let proxy = Proxy {
        kind: crate::ProxyKind::Socks5,
        host: "127.0.0.1".to_string(),
        port,
        credentials: None,
    };
    let error = failed_connect(21, Some(&proxy), SHORT).await;
    assert_eq!(error.reason(), Some(Reason::TimedOut), "{error}");
    assert_eq!(error.address(), Some(&HostAddress::new("127.0.0.1", 21)));
    assert_eq!(error.hop(), Some(proxy.label().as_str()));
}
