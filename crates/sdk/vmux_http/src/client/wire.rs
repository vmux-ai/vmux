use std::io::{self, BufReader, Read};
use std::sync::Arc;

use http::{HeaderMap, Method, StatusCode};
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig as TlsClientConfig, RootCertStore};
use url::Url;

use super::codec::{HeaderReader, RequestWriter};
use super::error::HttpClientError;
use super::stream::{ClientDial, ClientStream};
use super::{ClientConfig, ClientResponse};

enum BodyFraming {
    Empty,
    Fixed(u64),
    Chunked { remaining: usize, done: bool },
    UntilEof,
}

pub(super) struct HttpBodyReader {
    reader: BufReader<ClientStream>,
    framing: BodyFraming,
}

impl Read for HttpBodyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        match &mut self.framing {
            BodyFraming::Empty => Ok(0),
            BodyFraming::UntilEof => self.reader.read(buf),
            BodyFraming::Fixed(remaining) => {
                if *remaining == 0 {
                    return Ok(0);
                }
                let cap = (*remaining).min(buf.len() as u64) as usize;
                let read = self.reader.read(&mut buf[..cap])?;
                *remaining = remaining.saturating_sub(read as u64);
                Ok(read)
            }
            BodyFraming::Chunked { remaining, done } => loop {
                if *done {
                    return Ok(0);
                }
                if *remaining > 0 {
                    let cap = (*remaining).min(buf.len());
                    let read = self.reader.read(&mut buf[..cap])?;
                    if read == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "unexpected EOF inside HTTP chunk",
                        ));
                    }
                    *remaining -= read;
                    if *remaining == 0 {
                        let mut crlf = [0u8; 2];
                        self.reader.read_exact(&mut crlf)?;
                    }
                    return Ok(read);
                }
                let line = HeaderReader(&mut self.reader).read_line()?;
                let size_hex = line.trim().split(';').next().unwrap_or("").trim();
                let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP chunk size")
                })?;
                if size == 0 {
                    loop {
                        let trailer = HeaderReader(&mut self.reader).read_line()?;
                        if trailer.trim().is_empty() {
                            break;
                        }
                    }
                    *done = true;
                    return Ok(0);
                }
                *remaining = size;
            },
        }
    }
}

pub(super) struct TlsStore<'a>(pub(super) &'a [Vec<u8>]);

impl TlsStore<'_> {
    pub(super) fn build(&self) -> Result<Arc<TlsClientConfig>, HttpClientError> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        for der in self.0 {
            roots
                .add(CertificateDer::from(der.clone()))
                .map_err(|error| HttpClientError::InvalidRootCertificate(error.to_string()))?;
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = TlsClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|error| HttpClientError::TlsConfig(error.to_string()))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Arc::new(config))
    }
}

pub(super) struct ClientWire<'a>(pub(super) &'a ClientConfig);

impl ClientWire<'_> {
    pub(super) fn execute(
        &self,
        tls: &Arc<TlsClientConfig>,
        method: &Method,
        url: &Url,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<ClientResponse, HttpClientError> {
        let host = url.host_str().ok_or(HttpClientError::MissingHost)?;
        let port = url
            .port_or_known_default()
            .ok_or_else(|| HttpClientError::UnsupportedScheme(url.scheme().to_string()))?;
        let mut stream = ClientStream::try_from(ClientDial {
            scheme: url.scheme(),
            host,
            port,
            connect_timeout: self.0.connect_timeout,
            io_timeout: self.0.timeout,
            tls,
        })?;
        RequestWriter(self.0.user_agent.as_deref()).write(
            &mut stream,
            method,
            url,
            headers,
            body,
        )?;
        let mut reader = BufReader::new(stream);
        let (status, response_headers) = HeaderReader(&mut reader).read_head()?;
        let content_length = response_headers
            .get(http::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        let chunked = response_headers
            .get_all(http::header::TRANSFER_ENCODING)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.to_ascii_lowercase().contains("chunked"));
        let framing = if method == Method::HEAD
            || status == StatusCode::NO_CONTENT
            || status == StatusCode::NOT_MODIFIED
            || status.is_informational()
        {
            BodyFraming::Empty
        } else if chunked {
            BodyFraming::Chunked {
                remaining: 0,
                done: false,
            }
        } else if let Some(len) = content_length {
            BodyFraming::Fixed(len)
        } else {
            BodyFraming::UntilEof
        };
        Ok(ClientResponse {
            status,
            headers: response_headers,
            url: url.clone(),
            content_length,
            body: HttpBodyReader { reader, framing },
        })
    }
}
