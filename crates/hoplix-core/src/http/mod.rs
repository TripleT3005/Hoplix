mod auth;
mod client;
pub(crate) mod transport;

use std::io;

use crate::{Error, ErrorKind};

pub(crate) use auth::Credentials;
pub(crate) use client::{Client, Endpoint, Request, Response};

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

// Heads

impl Head {
    pub(crate) fn of<B>(response: &hyper::Response<B>) -> Self {
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).trim().to_string(),
                )
            })
            .collect();
        Self {
            status: response.status().as_u16(),
            headers,
        }
    }

    pub fn header<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.values(name).next()
    }

    pub fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn is_redirect(&self) -> bool {
        matches!(self.status, 301 | 302 | 303 | 307 | 308)
    }
}

// Errors

pub(crate) fn io_error(error: &io::Error) -> Error {
    Error::new(ErrorKind::ConnectionFailed, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::Response;

    #[test]
    fn heads_name_status_and_headers() {
        let response = Response::builder()
            .status(207)
            .header("Content-Type", "text/xml")
            .header("DAV", "1")
            .header("DAV", " 2 ")
            .body(())
            .expect("valid");
        let head = Head::of(&response);
        assert_eq!(head.status, 207);
        assert!(head.is_success() && !head.is_redirect());
        assert_eq!(head.header("content-type"), Some("text/xml"));
        assert_eq!(head.values("dav").collect::<Vec<_>>(), ["1", "2"]);
        let moved = Head::of(&Response::builder().status(308).body(()).expect("valid"));
        assert!(moved.is_redirect() && !moved.is_success());
    }
}
