use std::io;
use std::path::{Path, PathBuf};
use std::str;
use std::time::Duration;

use crate::platform::{UnixHttpRequest, UnixHttpResponse};

#[derive(Clone)]
pub(crate) struct UnixHttp {
    pub(crate) socket: PathBuf,
    pub(crate) timeout: Duration,
}

impl From<&Path> for UnixHttp {
    fn from(path: &Path) -> Self {
        Self {
            socket: path.to_path_buf(),
            timeout: Duration::from_secs(2),
        }
    }
}

pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
}

impl TryFrom<(&UnixHttp, &str)> for Response {
    type Error = io::Error;

    fn try_from((http, path): (&UnixHttp, &str)) -> io::Result<Self> {
        let bytes = UnixHttpResponse::try_from(UnixHttpRequest {
            socket: &http.socket,
            timeout: http.timeout,
            method: "GET",
            path,
            body: &[],
        })?
        .0;
        Self::try_from(bytes)
    }
}

impl TryFrom<(&UnixHttp, &str, &[u8])> for Response {
    type Error = io::Error;

    fn try_from((http, path, body): (&UnixHttp, &str, &[u8])) -> io::Result<Self> {
        let bytes = UnixHttpResponse::try_from(UnixHttpRequest {
            socket: &http.socket,
            timeout: http.timeout,
            method: "POST",
            path,
            body,
        })?
        .0;
        Self::try_from(bytes)
    }
}

impl TryFrom<Vec<u8>> for Response {
    type Error = io::Error;

    fn try_from(bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed before the HTTP response",
            ));
        }
        let boundary = bytes
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing HTTP headers"))?;
        let headers = str::from_utf8(&bytes[..boundary]).map_err(io::Error::other)?;
        let mut lines = headers.split("\r\n");
        let mut status_line = lines.next().unwrap_or_default().split_whitespace();
        let version = status_line.next().unwrap_or_default();
        if version != "HTTP/1.0" && version != "HTTP/1.1" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid HTTP version",
            ));
        }
        let status = status_line
            .next()
            .and_then(|code| code.parse::<u16>().ok())
            .filter(|code| (100..=599).contains(code))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP status"))?;
        let body = bytes[boundary + 4..].to_vec();
        for line in lines {
            let Some((key, value)) = line.split_once(':') else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid HTTP header",
                ));
            };
            if key.eq_ignore_ascii_case("content-length") {
                let length = value.trim().parse::<usize>().map_err(io::Error::other)?;
                if length != body.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "truncated HTTP body",
                    ));
                }
            }
            if key.eq_ignore_ascii_case("transfer-encoding") {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported HTTP transfer encoding",
                ));
            }
        }
        Ok(Self { status, body })
    }
}

impl TryFrom<Response> for Vec<u8> {
    type Error = io::Error;

    fn try_from(response: Response) -> io::Result<Self> {
        if (200..300).contains(&response.status) {
            return Ok(response.body);
        }
        Err(io::Error::other(format!(
            "HTTP {}: {}",
            response.status,
            String::from_utf8_lossy(&response.body)
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_readiness_accepts_http11_and_rejects_truncated_responses() {
        let response =
            Response::try_from(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK".to_vec()).unwrap();
        assert_eq!(Vec::<u8>::try_from(response).unwrap(), b"OK");
        let error = Response::try_from(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nO".to_vec())
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert!(
            Vec::<u8>::try_from(
                Response::try_from(b"HTTP/1.0 500 Broken\r\n\r\nfailed".to_vec()).unwrap()
            )
            .is_err()
        );
    }
}
