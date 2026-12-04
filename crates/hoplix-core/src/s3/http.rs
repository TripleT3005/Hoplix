use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper::body::{Body as _, Bytes, Incoming};
use hyper::header::{CONTENT_LENGTH, HeaderName, HeaderValue};
use hyper::{Method, Response};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::BoxFuture;
use crate::http::transport::{self, Connection, ReadError};

// Types

pub(crate) trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

pub(crate) type Stream = Box<dyn Duplex>;

pub(crate) type Connector =
    Arc<dyn Fn() -> BoxFuture<'static, crate::Result<Stream>> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    pub method: &'static str,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

pub(crate) struct Body {
    incoming: Incoming,
    pending: Bytes,
    connection: Connection,
}

// Requests

impl Request {
    fn to_hyper(&self) -> io::Result<hyper::Request<transport::RequestBody>> {
        let method =
            Method::from_bytes(self.method.as_bytes()).map_err(|_| invalid_request("method"))?;
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(&self.target)
            .body(transport::full_body(self.body.clone()))
            .map_err(|_| invalid_request("target"))?;
        let headers = request.headers_mut();
        for (name, value) in &self.headers {
            let name =
                HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid_request("header"))?;
            let value = HeaderValue::from_str(value).map_err(|_| invalid_request("header"))?;
            headers.append(name, value);
        }
        // S3 servers expect a length on every upload, also an empty one.
        if !self.body.is_empty() || matches!(self.method, "PUT" | "POST") {
            headers.insert(CONTENT_LENGTH, HeaderValue::from(self.body.len()));
        }
        Ok(request)
    }
}

pub(crate) async fn exchange(
    mut connection: Connection,
    request: &Request,
) -> io::Result<(Head, Body)> {
    let response = connection.send(request.to_hyper()?).await?;
    Ok(split(response, connection))
}

// Responses

impl Head {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn split(response: Response<Incoming>, connection: Connection) -> (Head, Body) {
    let (parts, incoming) = response.into_parts();
    let headers = parts
        .headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).trim().to_string(),
            )
        })
        .collect();
    let head = Head {
        status: parts.status.as_u16(),
        headers,
    };
    let body = Body {
        incoming,
        pending: Bytes::new(),
        connection,
    };
    (head, body)
}

// Bodies

impl Body {
    pub(crate) async fn read_all(self, limit: usize) -> io::Result<(Vec<u8>, Connection)> {
        let mut data = self.pending.to_vec();
        let limit = limit
            .checked_sub(data.len())
            .ok_or_else(|| invalid("response too large"))?;
        let rest = transport::read_limited(self.incoming, limit)
            .await
            .map_err(|error| match error {
                ReadError::TooLarge => invalid("response too large"),
                ReadError::Failed(error) => error,
            })?;
        data.extend_from_slice(&rest);
        Ok((data, self.connection))
    }
}

impl AsyncRead for Body {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        while this.pending.is_empty() {
            match Pin::new(&mut this.incoming).poll_frame(context) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(io::Error::other(error))),
                Poll::Ready(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        this.pending = data;
                    }
                }
            }
        }
        let count = this.pending.len().min(output.remaining());
        output.put_slice(&this.pending.split_to(count));
        Poll::Ready(Ok(()))
    }
}

// Errors

fn invalid(part: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid HTTP response: {part}"),
    )
}

fn invalid_request(part: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("invalid HTTP request: {part}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type Requests = Arc<Mutex<Vec<Vec<u8>>>>;

    fn request(method: &'static str, body: &[u8]) -> Request {
        Request {
            method,
            target: "/bucket/a%20b?uploadId=1".to_string(),
            headers: vec![
                ("Host".to_string(), "s3.example.test".to_string()),
                ("x-amz-date".to_string(), "20260315T130000Z".to_string()),
            ],
            body: body.to_vec(),
        }
    }

    async fn respond(raw: &[u8], method: &'static str) -> (Requests, io::Result<(Head, Body)>) {
        let (client, mut server) = tokio::io::duplex(1024);
        let raw = raw.to_vec();
        let requests = Requests::default();
        let seen = Arc::clone(&requests);
        tokio::spawn(async move {
            let mut received = Vec::new();
            let mut buffer = [0; 1024];
            while !received.windows(4).any(|window| window == b"\r\n\r\n") {
                match server.read(&mut buffer).await {
                    Ok(0) | Err(_) => return,
                    Ok(count) => received.extend_from_slice(&buffer[..count]),
                }
            }
            seen.lock().expect("poisoned").push(received);
            for piece in raw.chunks(7) {
                if server.write_all(piece).await.is_err() {
                    return;
                }
            }
        });
        let connection = Connection::open(client).await.expect("handshake failed");
        let result = exchange(connection, &request(method, b"")).await;
        (requests, result)
    }

    async fn body_of(raw: &[u8], limit: usize) -> io::Result<Vec<u8>> {
        let (_, result) = respond(raw, "GET").await;
        let (_, body) = result?;
        Ok(body.read_all(limit).await?.0)
    }

    #[test]
    fn requests_carry_their_headers_and_length() {
        let put = request("PUT", b"data").to_hyper().expect("valid");
        assert_eq!(put.method(), Method::PUT);
        assert_eq!(put.uri(), "/bucket/a%20b?uploadId=1");
        assert_eq!(put.headers()["host"], "s3.example.test");
        assert_eq!(put.headers()["content-length"], "4");
        let get = request("GET", b"").to_hyper().expect("valid");
        assert!(!get.headers().contains_key(CONTENT_LENGTH));
        let post = request("POST", b"").to_hyper().expect("valid");
        assert_eq!(post.headers()["content-length"], "0");
        let mut broken = request("GET", b"");
        broken
            .headers
            .push(("X-Bad".to_string(), "a\r\nb".to_string()));
        assert!(broken.to_hyper().is_err());
    }

    #[tokio::test]
    async fn requests_reach_the_server_in_order() {
        let (requests, _) = respond(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", "GET").await;
        let requests = requests.lock().expect("poisoned");
        let text = String::from_utf8_lossy(&requests[0]);
        assert!(text.starts_with(
            "GET /bucket/a%20b?uploadId=1 HTTP/1.1\r\nHost: s3.example.test\r\n\
             X-Amz-Date: 20260315T130000Z\r\n"
        ));
    }

    #[tokio::test]
    async fn length_framed_bodies_stop_at_the_length() {
        let (_, result) = respond(
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 5\r\nETag: \"x\"\r\n\r\nhello",
            "GET",
        )
        .await;
        let (head, body) = result.expect("receiving failed");
        assert_eq!(head.status, 200);
        assert_eq!(head.header("ETag"), Some("\"x\""));
        assert_eq!(
            body.read_all(100).await.expect("reading failed").0,
            b"hello"
        );
    }

    #[tokio::test]
    async fn chunked_bodies_are_decoded_while_streaming() {
        let (_, result) = respond(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
              5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\nX-Trailer: 1\r\n\r\n",
            "GET",
        )
        .await;
        let (_, mut body) = result.expect("receiving failed");
        let mut first = [0; 3];
        body.read_exact(&mut first).await.expect("reading failed");
        let mut rest = Vec::new();
        body.read_to_end(&mut rest).await.expect("reading failed");
        assert_eq!([&first[..], &rest].concat(), b"hello, world");
    }

    #[tokio::test]
    async fn truncated_and_oversized_bodies_fail() {
        assert!(
            body_of(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort", 100)
                .await
                .is_err()
        );
        assert!(
            body_of(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
                100
            )
            .await
            .is_err()
        );
        let error = body_of(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789",
            4,
        )
        .await
        .expect_err("accepted");
        assert_eq!(
            error.to_string(),
            "invalid HTTP response: response too large"
        );
    }

    #[tokio::test]
    async fn heads_and_closing_connections_are_handled() {
        let (_, result) = respond(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 120\r\n\r\n",
            "HEAD",
        )
        .await;
        let (head, body) = result.expect("receiving failed");
        assert_eq!(head.status, 404);
        assert_eq!(body.read_all(10).await.expect("reading failed").0, b"");

        let raw = b"HTTP/1.0 200 OK\r\n\r\nuntil the end";
        assert_eq!(
            body_of(raw, 100).await.expect("reading failed"),
            b"until the end"
        );
    }

    #[tokio::test]
    async fn broken_heads_are_refused() {
        for raw in [
            &b"garbage\r\n\r\n"[..],
            b"HTTP/1.1 abc OK\r\n\r\n",
            b"HTTP/1.1 200",
        ] {
            let (_, result) = respond(raw, "GET").await;
            assert!(result.is_err(), "{raw:?} was accepted");
        }
    }
}
