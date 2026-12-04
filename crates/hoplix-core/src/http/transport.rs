use std::io;

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::{Body as _, Bytes, Incoming};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};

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

// Bodies

pub(crate) fn empty_body() -> RequestBody {
    Empty::new().map_err(|never| match never {}).boxed()
}

pub(crate) fn full_body(data: impl Into<Bytes>) -> RequestBody {
    Full::new(data.into())
        .map_err(|never| match never {})
        .boxed()
}

pub(crate) async fn read_limited(
    mut body: Incoming,
    limit: usize,
) -> std::result::Result<Vec<u8>, ReadError> {
    if body
        .size_hint()
        .lower()
        .try_into()
        .is_ok_and(|lower: usize| lower > limit)
    {
        return Err(ReadError::TooLarge);
    }
    let mut data = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| ReadError::Failed(to_io(error)))?;
        if let Ok(chunk) = frame.into_data() {
            if data.len() + chunk.len() > limit {
                return Err(ReadError::TooLarge);
            }
            data.extend_from_slice(&chunk);
        }
    }
    Ok(data)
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
