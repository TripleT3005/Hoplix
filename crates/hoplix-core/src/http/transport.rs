use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;

// Constants

const MAX_BUFFER: usize = 64 * 1024;

// Types

pub(crate) type RequestBody = BoxBody<Bytes, io::Error>;

pub(crate) struct Connection {
    sender: SendRequest<RequestBody>,
}

#[derive(Debug)]
pub(crate) enum ReadError {
    TooLarge,
    Failed(io::Error),
}

pub(crate) struct BodyReader {
    incoming: Incoming,
    pending: Bytes,
}

pub(crate) struct BodySender {
    sender: mpsc::Sender<Piece>,
}

enum Piece {
    Data(Bytes),
    End,
}

struct ChannelBody {
    receiver: mpsc::Receiver<Piece>,
    ended: bool,
}

// Request bodies

pub(crate) fn empty_body() -> RequestBody {
    Empty::new().map_err(|never| match never {}).boxed()
}

pub(crate) fn full_body(data: impl Into<Bytes>) -> RequestBody {
    Full::new(data.into())
        .map_err(|never| match never {})
        .boxed()
}

pub(crate) fn channel_body() -> (BodySender, RequestBody) {
    let (sender, receiver) = mpsc::channel(1);
    let body = ChannelBody {
        receiver,
        ended: false,
    };
    (BodySender { sender }, body.boxed())
}

impl BodySender {
    pub(crate) async fn send(&self, data: Bytes) -> io::Result<()> {
        self.sender
            .send(Piece::Data(data))
            .await
            .map_err(|_| closed())
    }

    pub(crate) async fn finish(self) -> io::Result<()> {
        self.sender.send(Piece::End).await.map_err(|_| closed())
    }
}

impl Body for ChannelBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        if self.ended {
            return Poll::Ready(None);
        }
        Poll::Ready(match ready!(self.receiver.poll_recv(context)) {
            Some(Piece::Data(data)) => Some(Ok(Frame::data(data))),
            Some(Piece::End) => {
                self.ended = true;
                None
            }
            // An error instead of an end keeps hyper from completing a body that was abandoned.
            None => Some(Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the upload was aborted",
            ))),
        })
    }

    fn is_end_stream(&self) -> bool {
        self.ended
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}

// Response bodies

pub(crate) async fn read_limited(
    body: Incoming,
    limit: usize,
) -> std::result::Result<Vec<u8>, ReadError> {
    BodyReader::new(body).read_limited(limit).await
}

impl BodyReader {
    pub(crate) fn new(incoming: Incoming) -> Self {
        Self {
            incoming,
            pending: Bytes::new(),
        }
    }

    pub(crate) async fn read_limited(
        mut self,
        limit: usize,
    ) -> std::result::Result<Vec<u8>, ReadError> {
        let declared = self.incoming.size_hint().lower();
        if usize::try_from(declared).is_ok_and(|declared| declared > limit) {
            return Err(ReadError::TooLarge);
        }
        let mut data = self.pending.to_vec();
        while let Some(frame) = self.incoming.frame().await {
            let frame = frame.map_err(|error| ReadError::Failed(to_io(error)))?;
            if let Ok(chunk) = frame.into_data() {
                if data.len() + chunk.len() > limit {
                    return Err(ReadError::TooLarge);
                }
                data.extend_from_slice(&chunk);
            }
        }
        if data.len() > limit {
            return Err(ReadError::TooLarge);
        }
        Ok(data)
    }
}

impl AsyncRead for BodyReader {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        while this.pending.is_empty() {
            match ready!(Pin::new(&mut this.incoming).poll_frame(context)) {
                None => return Poll::Ready(Ok(())),
                Some(Err(error)) => return Poll::Ready(Err(to_io(error))),
                Some(Ok(frame)) => {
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

// Connections

impl Connection {
    pub(crate) async fn open<S>(stream: S) -> io::Result<Self>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (sender, connection) = http1::Builder::new()
            .title_case_headers(true)
            .max_buf_size(MAX_BUFFER)
            .handshake(TokioIo::new(stream))
            .await
            .map_err(to_io)?;
        // The connection task ends with the connection; its errors reach the caller through send.
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(Self { sender })
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }

    pub(crate) async fn send(
        &mut self,
        request: Request<RequestBody>,
    ) -> io::Result<Response<Incoming>> {
        self.sender.ready().await.map_err(to_io)?;
        self.sender.send_request(request).await.map_err(to_io)
    }
}

// Errors

fn to_io(error: hyper::Error) -> io::Error {
    io::Error::other(error)
}

fn closed() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "the connection closed during the upload",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn channel_bodies_stream_chunks_and_end() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let mut connection = Connection::open(client).await.expect("handshake failed");
        let (sender, body) = channel_body();
        let request = Request::put("/x")
            .header("Transfer-Encoding", "chunked")
            .body(body)
            .expect("valid");
        let answer = tokio::spawn(async move { connection.send(request).await });
        sender
            .send(Bytes::from_static(b"hello"))
            .await
            .expect("sent");
        sender.finish().await.expect("finished");
        let mut received = Vec::new();
        let mut buffer = [0; 1024];
        while !received.ends_with(b"0\r\n\r\n") {
            let read = server.read(&mut buffer).await.expect("read");
            assert_ne!(read, 0, "the body did not end");
            received.extend_from_slice(&buffer[..read]);
        }
        let text = String::from_utf8_lossy(&received);
        assert!(text.ends_with("\r\n\r\n5\r\nhello\r\n0\r\n\r\n"), "{text}");
        server
            .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n")
            .await
            .expect("answered");
        let response = answer.await.expect("joined").expect("answered");
        assert_eq!(response.status(), 201);
    }

    #[tokio::test]
    async fn abandoned_channel_bodies_never_end() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let mut connection = Connection::open(client).await.expect("handshake failed");
        let (sender, body) = channel_body();
        let request = Request::put("/x")
            .header("Transfer-Encoding", "chunked")
            .body(body)
            .expect("valid");
        let answer = tokio::spawn(async move { connection.send(request).await });
        sender
            .send(Bytes::from_static(b"part"))
            .await
            .expect("sent");
        drop(sender);
        assert!(answer.await.expect("joined").is_err());
        let mut received = Vec::new();
        let _ = server.read_to_end(&mut received).await;
        let text = String::from_utf8_lossy(&received);
        assert!(!text.ends_with("0\r\n\r\n"), "{text:?}");
    }

    #[tokio::test]
    async fn readers_stream_and_limit_bodies() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let mut connection = Connection::open(client).await.expect("handshake failed");
        tokio::spawn(async move {
            let mut buffer = [0; 1024];
            let _ = server.read(&mut buffer).await;
            let _ = server
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n")
                .await;
            let mut rest = Vec::new();
            let _ = server.read_to_end(&mut rest).await;
        });
        let request = Request::get("/").body(empty_body()).expect("valid");
        let response = connection.send(request).await.expect("answered");
        let mut reader = BodyReader::new(response.into_body());
        let mut first = [0; 2];
        reader.read_exact(&mut first).await.expect("read");
        assert_eq!(&first, b"ab");
        assert!(matches!(
            reader.read_limited(3).await,
            Err(ReadError::TooLarge)
        ));
    }
}
