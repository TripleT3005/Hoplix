use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use hyper::header::{CONNECTION, HOST, LOCATION, USER_AGENT};
use hyper::{Request, StatusCode};
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::Verifier;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::http::transport::{Connection, ReadError, empty_body, read_limited};
use crate::{Error, ErrorKind, Result};

// Constants

pub(crate) const MAX_RESPONSE: usize = 1024 * 1024;
pub(crate) const MAX_REDIRECTS: usize = 3;
pub(crate) const TIMEOUT: Duration = Duration::from_secs(15);
const ALLOWED_DOMAIN: &str = "github.com";
const HTTPS_PORT: u16 = 443;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Url {
    pub host: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Response {
    Body(Vec<u8>),
    Redirect(String),
}

// Addresses

impl Url {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("https://")?;
        let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (host, path) = rest.split_at(split);
        let host = host.to_ascii_lowercase();
        if !is_allowed_host(&host) {
            return None;
        }
        Self::with_path(host, path)
    }

    pub(crate) fn resolve(&self, location: &str) -> Option<Self> {
        let location = location.trim();
        if location.starts_with('/') && !location.starts_with("//") {
            return Self::with_path(self.host.clone(), location);
        }
        Self::parse(location)
    }

    fn with_path(host: String, path: &str) -> Option<Self> {
        let path = path.split('#').next().unwrap_or_default();
        let path = if path.is_empty() {
            "/".to_string()
        } else if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_string()
        };
        let valid = path.bytes().all(|byte| byte.is_ascii_graphic());
        valid.then_some(Self { host, path })
    }
}

fn is_allowed_host(host: &str) -> bool {
    let valid = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.');
    valid
        && (host == ALLOWED_DOMAIN
            || host
                .strip_suffix(ALLOWED_DOMAIN)
                .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1))
}

// Requests

async fn exchange<S>(stream: S, url: &Url, user_agent: &str) -> Result<Response>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let failed = |error: io::Error| connection_error(&url.host, &error);
    let mut connection = Connection::open(stream).await.map_err(failed)?;
    let request = Request::get(url.path.as_str())
        .header(HOST, url.host.as_str())
        .header(USER_AGENT, user_agent)
        .header(CONNECTION, "close")
        .body(empty_body())
        .map_err(|_| invalid_address(&url.path))?;
    let response = connection.send(request).await.map_err(failed)?;
    let status = response.status();
    if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|location| location.to_str().ok())
            .ok_or_else(|| malformed("redirect"))?;
        return Ok(Response::Redirect(location.to_string()));
    }
    if status != StatusCode::OK {
        return Err(Error::new(
            ErrorKind::Other,
            format!("HTTP {}", status.as_u16()),
        ));
    }
    match read_limited(response.into_body(), MAX_RESPONSE).await {
        Ok(body) => Ok(Response::Body(body)),
        Err(ReadError::TooLarge) => Err(too_large()),
        Err(ReadError::Failed(error)) => Err(failed(error)),
    }
}

pub(crate) async fn get_with<C, F, S>(
    url: &str,
    user_agent: &str,
    mut connect: C,
) -> Result<Vec<u8>>
where
    C: FnMut(String) -> F,
    F: Future<Output = Result<S>>,
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let mut current = Url::parse(url).ok_or_else(|| invalid_address(url))?;
    for _ in 0..=MAX_REDIRECTS {
        let stream = connect(current.host.clone()).await?;
        match exchange(stream, &current, user_agent).await? {
            Response::Body(body) => return Ok(body),
            Response::Redirect(location) => {
                current = current
                    .resolve(&location)
                    .ok_or_else(|| invalid_address(&location))?;
            }
        }
    }
    Err(Error::new(ErrorKind::Other, "too many redirects"))
}

pub(crate) async fn get(url: &str, user_agent: &str) -> Result<Vec<u8>> {
    let config = tls_config()?;
    let request = get_with(url, user_agent, |host| connect(Arc::clone(&config), host));
    tokio::time::timeout(TIMEOUT, request)
        .await
        .map_err(|_| Error::new(ErrorKind::ConnectionFailed, "timed out"))?
}

// Connections

fn tls_config() -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Verifier::new(Arc::clone(&provider)).map_err(tls_error)?;
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(tls_error)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

async fn connect(config: Arc<ClientConfig>, host: String) -> Result<TlsStream<TcpStream>> {
    let tcp = TcpStream::connect((host.as_str(), HTTPS_PORT))
        .await
        .map_err(|error| connection_error(&host, &error))?;
    let name = ServerName::try_from(host.clone()).map_err(|_| invalid_address(&host))?;
    TlsConnector::from(config)
        .connect(name, tcp)
        .await
        .map_err(|error| connection_error(&host, &error))
}

// Errors

fn connection_error(host: &str, error: &io::Error) -> Error {
    Error::new(ErrorKind::ConnectionFailed, format!("{host}: {error}"))
}

fn tls_error(error: rustls::Error) -> Error {
    Error::new(ErrorKind::Other, error.to_string())
}

fn invalid_address(address: &str) -> Error {
    Error::new(ErrorKind::Other, format!("address not allowed: {address}"))
}

fn malformed(part: &str) -> Error {
    Error::new(ErrorKind::Other, format!("invalid HTTP response: {part}"))
}

fn too_large() -> Error {
    Error::new(ErrorKind::Other, "response too large")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    const USER_AGENT: &str = "Hoplix/1.2.3";

    type Requests = Arc<Mutex<Vec<String>>>;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap_or_else(|| panic!("{text} did not parse"))
    }

    fn server(response: Vec<u8>, requests: Requests) -> DuplexStream {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match server.read(&mut buffer).await {
                    Ok(0) | Err(_) => return,
                    Ok(count) => request.extend_from_slice(&buffer[..count]),
                }
            }
            requests
                .lock()
                .expect("the request list is poisoned")
                .push(String::from_utf8_lossy(&request).into_owned());
            let _ = server.write_all(&response).await;
        });
        client
    }

    async fn fetch(response: &str) -> Result<Vec<u8>> {
        let requests = Requests::default();
        let response = response.as_bytes().to_vec();
        get_with("https://api.github.com/x", USER_AGENT, |_| {
            let stream = server(response.clone(), Arc::clone(&requests));
            async move { Ok(stream) }
        })
        .await
    }

    // Addresses

    #[test]
    fn only_github_hosts_are_allowed() {
        assert_eq!(
            url("https://api.github.com/repos/a/b/releases?per_page=10"),
            Url {
                host: "api.github.com".to_string(),
                path: "/repos/a/b/releases?per_page=10".to_string(),
            }
        );
        assert_eq!(url("https://GitHub.com").path, "/");
        assert_eq!(url("https://github.com?x=1#top").path, "/?x=1");
        for text in [
            "http://api.github.com/",
            "https://evilgithub.com/",
            "https://github.com.evil.example/",
            "https://user@github.com/",
            "https://github.com:8443/",
            "https://.github.com/",
            "https://example.com/",
            "https://github.com/a b",
        ] {
            assert_eq!(Url::parse(text), None, "{text} was allowed");
        }
    }

    #[test]
    fn redirects_resolve_relative_and_absolute_locations() {
        let base = url("https://api.github.com/repos/a/b/releases");
        assert_eq!(
            base.resolve("/repositories/1/releases"),
            Some(url("https://api.github.com/repositories/1/releases"))
        );
        assert_eq!(
            base.resolve("https://github.com/a/b"),
            Some(url("https://github.com/a/b"))
        );
        assert_eq!(base.resolve("//example.com/x"), None);
        assert_eq!(base.resolve("https://example.com/x"), None);
        assert_eq!(base.resolve("relative"), None);
    }

    // Requests

    #[tokio::test]
    async fn requests_send_only_the_needed_headers() {
        let requests = Requests::default();
        get_with("https://api.github.com/x?y=1", USER_AGENT, |_| {
            let stream = server(
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec(),
                Arc::clone(&requests),
            );
            async move { Ok(stream) }
        })
        .await
        .expect("the request failed");
        assert_eq!(
            requests.lock().expect("poisoned")[0],
            "GET /x?y=1 HTTP/1.1\r\nHost: api.github.com\r\nUser-Agent: Hoplix/1.2.3\r\n\
             Connection: close\r\n\r\n"
        );
    }

    // Responses

    #[tokio::test]
    async fn content_length_limits_the_body() {
        let body = fetch("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello world").await;
        assert_eq!(body.expect("failed"), b"hello");
        let body = fetch("HTTP/1.0 200 OK\r\nServer: x\r\n\r\nuntil end").await;
        assert_eq!(body.expect("failed"), b"until end");
        assert!(
            fetch("HTTP/1.1 200 OK\r\ncontent-length: 50\r\n\r\nshort")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn chunked_bodies_are_decoded() {
        let body = fetch(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
             5\r\nhello\r\n7;name=x\r\n, world\r\nA\r\n and more!\r\n0\r\nTrailer: x\r\n\r\n",
        )
        .await;
        assert_eq!(body.expect("failed"), b"hello, world and more!");
        for raw in [
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhelloXX0\r\n\r\n",
        ] {
            assert!(fetch(raw).await.is_err(), "{raw:?} was accepted");
        }
    }

    #[tokio::test]
    async fn bad_statuses_and_garbage_are_reported() {
        let error = fetch("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
            .await
            .expect_err("403 was accepted");
        assert_eq!(error.detail(), "HTTP 403");
        assert!(fetch("HTTP/1.1 302 Found\r\n\r\n").await.is_err());
        for raw in [
            "garbage\r\n\r\n",
            "SPDY/3 200 OK\r\n\r\n",
            "HTTP/1.1 abc OK\r\n\r\n",
        ] {
            assert!(fetch(raw).await.is_err(), "{raw:?} was accepted");
        }
    }

    #[tokio::test]
    async fn large_responses_are_refused() {
        let declared = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MAX_RESPONSE + 1
        );
        let error = fetch(&declared).await.expect_err("accepted");
        assert_eq!(error.detail(), "response too large");
        let mut streamed = "HTTP/1.1 200 OK\r\n\r\n".to_string();
        streamed.push_str(&"x".repeat(MAX_RESPONSE + 100));
        let error = fetch(&streamed).await.expect_err("accepted");
        assert_eq!(error.detail(), "response too large");
    }

    // Redirects

    #[tokio::test]
    async fn redirects_are_followed_to_github_hosts_only() {
        let requests = Requests::default();
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let mut responses = vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]".to_vec(),
            b"HTTP/1.1 307 Temporary\r\nLocation: https://github.com/b\r\n\r\n".to_vec(),
            b"HTTP/1.1 301 Moved\r\nLocation: /a?x=1\r\n\r\n".to_vec(),
        ];
        let body = get_with("https://api.github.com/start", USER_AGENT, |host| {
            hosts.lock().expect("poisoned").push(host);
            let response = responses.pop().expect("too many connections");
            let stream = server(response, Arc::clone(&requests));
            async move { Ok(stream) }
        })
        .await
        .expect("the request failed");
        assert_eq!(body, b"[]");
        assert_eq!(
            *hosts.lock().expect("poisoned"),
            ["api.github.com", "api.github.com", "github.com"]
        );
        let requests = requests.lock().expect("poisoned");
        assert!(requests[0].starts_with("GET /start HTTP/1.1\r\nHost: api.github.com\r\n"));
        assert!(requests[1].starts_with("GET /a?x=1 HTTP/1.1\r\n"));
        assert!(requests[2].starts_with("GET /b HTTP/1.1\r\nHost: github.com\r\n"));
        assert!(requests[2].contains("User-Agent: Hoplix/1.2.3\r\n"));
    }

    #[tokio::test]
    async fn foreign_and_endless_redirects_fail() {
        let error = fetch("HTTP/1.1 302 Found\r\nLocation: https://example.com/\r\n\r\n")
            .await
            .expect_err("a foreign redirect was followed");
        assert!(error.detail().contains("example.com"));

        let requests = Requests::default();
        let mut connections = 0;
        let error = get_with("https://api.github.com/", USER_AGENT, |_| {
            connections += 1;
            let stream = server(
                b"HTTP/1.1 302 Found\r\nLocation: /again\r\n\r\n".to_vec(),
                Arc::clone(&requests),
            );
            async move { Ok(stream) }
        })
        .await
        .expect_err("endless redirects were followed");
        assert_eq!(error.detail(), "too many redirects");
        assert_eq!(connections, MAX_REDIRECTS + 1);
    }
}
