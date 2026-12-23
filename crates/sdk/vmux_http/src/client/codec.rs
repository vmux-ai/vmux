use std::io::{self, BufRead, BufReader, Write};

use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use url::Url;

use super::error::HttpClientError;
use super::stream::ClientStream;

const MAX_HEADER_LINES: usize = 128;
const MAX_HEADER_LINE_BYTES: usize = 16 * 1024;

pub(super) struct RequestWriter<'a>(pub(super) Option<&'a str>);

impl RequestWriter<'_> {
    pub(super) fn write(
        &self,
        stream: &mut ClientStream,
        method: &Method,
        url: &Url,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<(), HttpClientError> {
        let path = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        let host_header = match url.port() {
            Some(port) => format!("{}:{port}", url.host_str().unwrap_or("")),
            None => url.host_str().unwrap_or("").to_string(),
        };
        let mut raw = Vec::with_capacity(256 + body.len());
        write!(
            raw,
            "{} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n",
            method.as_str()
        )
        .map_err(|error| HttpClientError::Io(error.to_string()))?;
        if !headers.contains_key(http::header::USER_AGENT)
            && let Some(ua) = self.0
        {
            write!(raw, "User-Agent: {ua}\r\n")
                .map_err(|error| HttpClientError::Io(error.to_string()))?;
        }
        if !body.is_empty() && !headers.contains_key(http::header::CONTENT_LENGTH) {
            write!(raw, "Content-Length: {}\r\n", body.len())
                .map_err(|error| HttpClientError::Io(error.to_string()))?;
        }
        for (name, value) in headers {
            if name == http::header::HOST || name == http::header::CONNECTION {
                continue;
            }
            let value = value
                .to_str()
                .map_err(|_| HttpClientError::NonAsciiHeaderValue {
                    name: name.to_string(),
                })?;
            write!(raw, "{}: {value}\r\n", name.as_str())
                .map_err(|error| HttpClientError::Io(error.to_string()))?;
        }
        raw.extend_from_slice(b"\r\n");
        raw.extend_from_slice(body);
        stream
            .write_all(&raw)
            .map_err(|error| HttpClientError::Io(error.to_string()))?;
        stream
            .flush()
            .map_err(|error| HttpClientError::Io(error.to_string()))
    }
}

pub(super) struct HeaderReader<'a>(pub(super) &'a mut BufReader<ClientStream>);

impl HeaderReader<'_> {
    pub(super) fn read_head(&mut self) -> Result<(StatusCode, HeaderMap), HttpClientError> {
        let status_line = self
            .read_line()
            .map_err(|error| HttpClientError::Io(error.to_string()))?;
        let mut parts = status_line.split_whitespace();
        let proto = parts.next().unwrap_or("");
        if !proto.starts_with("HTTP/1.") {
            return Err(HttpClientError::InvalidResponse(format!(
                "invalid HTTP status line: '{}'",
                status_line.trim()
            )));
        }
        let code_str = parts
            .next()
            .ok_or_else(|| HttpClientError::InvalidResponse("missing HTTP status code".into()))?;
        let code = code_str.parse::<u16>().map_err(|_| {
            HttpClientError::InvalidResponse(format!("invalid HTTP status code '{code_str}'"))
        })?;
        let status = StatusCode::from_u16(code)
            .map_err(|_| HttpClientError::InvalidResponse(format!("unknown HTTP status {code}")))?;
        let mut headers = HeaderMap::new();
        for _ in 0..MAX_HEADER_LINES {
            let line = self
                .read_line()
                .map_err(|error| HttpClientError::Io(error.to_string()))?;
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                return Ok((status, headers));
            }
            let Some((name, value)) = trimmed.split_once(':') else {
                return Err(HttpClientError::InvalidResponse(
                    "malformed HTTP response header".into(),
                ));
            };
            let header_name = HeaderName::from_bytes(name.trim().as_bytes())
                .map_err(|_| HttpClientError::InvalidHeaderName(name.trim().to_string()))?;
            let header_value = HeaderValue::from_str(value.trim()).map_err(|_| {
                HttpClientError::InvalidHeaderValue {
                    name: name.trim().to_string(),
                }
            })?;
            headers.append(header_name, header_value);
        }
        Err(HttpClientError::InvalidResponse(
            "HTTP response exceeded maximum header count".into(),
        ))
    }

    pub(super) fn read_line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        loop {
            let buf = self.0.fill_buf()?;
            if buf.is_empty() {
                if line.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "unexpected EOF reading HTTP header",
                    ));
                }
                break;
            }
            if let Some(pos) = buf.iter().position(|byte| *byte == b'\n') {
                let take = pos + 1;
                if line.len() + take > MAX_HEADER_LINE_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "HTTP header line exceeded limit",
                    ));
                }
                line.extend_from_slice(&buf[..take]);
                self.0.consume(take);
                break;
            }
            let len = buf.len();
            if line.len() + len > MAX_HEADER_LINE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "HTTP header line exceeded limit",
                ));
            }
            line.extend_from_slice(buf);
            self.0.consume(len);
        }
        String::from_utf8(line)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 HTTP header"))
    }
}
