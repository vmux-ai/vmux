use std::io::{self, BufReader, Read};
use std::sync::Arc;

use http::{HeaderMap, Method, StatusCode, header};
use rustls::crypto::ring;
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig as TlsClientConfig, RootCertStore};
use url::Url;

use super::codec::{HttpHead, HttpHeaderLine, RequestWritten};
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
                let line = HttpHeaderLine::try_from(&mut self.reader)?.0;
                let size_hex = line.trim().split(';').next().unwrap_or("").trim();
                let size = usize::from_str_radix(size_hex, 16).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP chunk size")
                })?;
                if size == 0 {
                    loop {
                        let trailer = HttpHeaderLine::try_from(&mut self.reader)?.0;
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

impl TryFrom<TlsStore<'_>> for Arc<TlsClientConfig> {
    type Error = HttpClientError;

    fn try_from(store: TlsStore<'_>) -> Result<Self, Self::Error> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        for der in store.0 {
            roots
                .add(CertificateDer::from(der.clone()))
                .map_err(|error| HttpClientError::InvalidRootCertificate(error.to_string()))?;
        }
        let provider = Arc::new(ring::default_provider());
        let config = TlsClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|error| HttpClientError::TlsConfig(error.to_string()))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Arc::new(config))
    }
}

pub(super) struct ClientWire<'a> {
    pub(super) config: &'a ClientConfig,
    pub(super) tls: &'a Arc<TlsClientConfig>,
    pub(super) method: &'a Method,
    pub(super) url: &'a Url,
    pub(super) headers: &'a HeaderMap,
    pub(super) body: &'a [u8],
}

impl TryFrom<ClientWire<'_>> for ClientResponse {
    type Error = HttpClientError;

    fn try_from(wire: ClientWire<'_>) -> Result<Self, Self::Error> {
        let host = wire.url.host_str().ok_or(HttpClientError::MissingHost)?;
        let port = wire
            .url
            .port_or_known_default()
            .ok_or_else(|| HttpClientError::UnsupportedScheme(wire.url.scheme().to_string()))?;
        let mut stream = ClientStream::try_from(ClientDial {
            scheme: wire.url.scheme(),
            host,
            port,
            connect_timeout: wire.config.connect_timeout,
            io_timeout: wire.config.timeout,
            tls: wire.tls,
        })?;
        let _ = RequestWritten::try_from((
            &mut stream,
            wire.config.user_agent.as_deref(),
            wire.method,
            wire.url,
            wire.headers,
            wire.body,
        ))?;
        let mut reader = BufReader::new(stream);
        let HttpHead {
            status,
            headers: response_headers,
        } = HttpHead::try_from(&mut reader)?;
        let content_length = response_headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        let chunked = response_headers
            .get_all(header::TRANSFER_ENCODING)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.to_ascii_lowercase().contains("chunked"));
        let framing = if wire.method == Method::HEAD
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
            url: wire.url.clone(),
            content_length,
            body: HttpBodyReader { reader, framing },
        })
    }
}
