#[cfg(feature = "client-async")]
use std::future::{Future, IntoFuture};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
#[cfg(feature = "client-async")]
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "client-async")]
use bytes::Bytes;
#[cfg(feature = "client-async")]
use http::{HeaderMap, Method, StatusCode, header};
#[cfg(feature = "client-async")]
use http_body_util::Full;
#[cfg(feature = "client-async")]
use hyper::body::Incoming;
#[cfg(feature = "client-async")]
use hyper::client::conn::http1;
#[cfg(feature = "client-async")]
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
#[cfg(feature = "client-async")]
use tokio::{net, time};
#[cfg(feature = "client-async")]
use url::Url;

use super::error::HttpClientError;

pub(super) struct ClientDial<'a> {
    pub(super) scheme: &'a str,
    pub(super) host: &'a str,
    pub(super) port: u16,
    pub(super) connect_timeout: Duration,
    pub(super) io_timeout: Duration,
    pub(super) tls: &'a Arc<ClientConfig>,
}

pub(super) enum ClientStream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl TryFrom<ClientDial<'_>> for ClientStream {
    type Error = HttpClientError;

    fn try_from(dial: ClientDial<'_>) -> Result<Self, HttpClientError> {
        let addrs: Vec<SocketAddr> = (dial.host, dial.port)
            .to_socket_addrs()
            .map_err(|error| HttpClientError::DnsResolutionFailed {
                host: dial.host.to_string(),
                port: dial.port,
                detail: error.to_string(),
            })?
            .collect();
        if addrs.is_empty() {
            return Err(HttpClientError::NoAddressesResolved {
                host: dial.host.to_string(),
                port: dial.port,
            });
        }
        let mut last_error = None;
        let mut connected = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, dial.connect_timeout) {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let tcp = connected.ok_or_else(|| HttpClientError::ConnectFailed {
            host: dial.host.to_string(),
            port: dial.port,
            detail: last_error
                .map(|error| error.to_string())
                .unwrap_or_else(|| "unknown error".into()),
        })?;
        let _ = tcp.set_read_timeout(Some(dial.io_timeout));
        let _ = tcp.set_write_timeout(Some(dial.io_timeout));
        match dial.scheme {
            "http" => Ok(Self::Plain(tcp)),
            "https" => {
                let server_name = ServerName::try_from(dial.host.to_string())
                    .map_err(|_| HttpClientError::InvalidTlsServerName(dial.host.to_string()))?;
                let conn = ClientConnection::new(Arc::clone(dial.tls), server_name)
                    .map_err(|error| HttpClientError::TlsHandshake(error.to_string()))?;
                Ok(Self::Tls(Box::new(StreamOwned::new(conn, tcp))))
            }
            other => Err(HttpClientError::UnsupportedScheme(other.to_string())),
        }
    }
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

#[cfg(feature = "client-async")]
pub(super) struct AsyncGet {
    pub(super) connect_timeout: Duration,
    pub(super) tls: Arc<ClientConfig>,
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
}

#[cfg(feature = "client-async")]
impl IntoFuture for AsyncGet {
    type Output = Result<(StatusCode, HeaderMap, Incoming), HttpClientError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let parsed = Url::parse(&self.url)
                .map_err(|error| HttpClientError::InvalidUrl(error.to_string()))?;
            let host = parsed
                .host_str()
                .ok_or(HttpClientError::MissingHost)?
                .to_string();
            let port = parsed
                .port_or_known_default()
                .ok_or_else(|| HttpClientError::UnsupportedScheme(parsed.scheme().to_string()))?;
            let tcp = time::timeout(
                self.connect_timeout,
                net::TcpStream::connect((host.as_str(), port)),
            )
            .await
            .map_err(|_| HttpClientError::ConnectTimedOut)?
            .map_err(|error| HttpClientError::ConnectFailed {
                host: host.clone(),
                port,
                detail: error.to_string(),
            })?;
            let path = match parsed.query() {
                Some(query) => format!("{}?{query}", parsed.path()),
                None => parsed.path().to_string(),
            };
            let host_header = match parsed.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.clone(),
            };
            let mut builder = hyper::Request::builder()
                .method(Method::GET)
                .uri(path)
                .header(header::HOST, host_header);
            for (name, value) in &self.headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            let req = builder
                .body(Full::new(Bytes::new()))
                .map_err(|error| HttpClientError::RequestBuild(error.to_string()))?;
            let response = match parsed.scheme() {
                "http" => {
                    let (mut sender, conn) = http1::handshake(TokioIo::new(tcp))
                        .await
                        .map_err(|error| HttpClientError::Io(error.to_string()))?;
                    tokio::spawn(async move {
                        let _ = conn.await;
                    });
                    sender
                        .send_request(req)
                        .await
                        .map_err(|error| HttpClientError::Io(error.to_string()))?
                }
                "https" => {
                    let server_name = ServerName::try_from(host.clone())
                        .map_err(|_| HttpClientError::InvalidTlsServerName(host))?;
                    let tls_stream = tokio_rustls::TlsConnector::from(self.tls)
                        .connect(server_name, tcp)
                        .await
                        .map_err(|error| HttpClientError::TlsHandshake(error.to_string()))?;
                    let (mut sender, conn) = http1::handshake(TokioIo::new(tls_stream))
                        .await
                        .map_err(|error| HttpClientError::Io(error.to_string()))?;
                    tokio::spawn(async move {
                        let _ = conn.await;
                    });
                    sender
                        .send_request(req)
                        .await
                        .map_err(|error| HttpClientError::Io(error.to_string()))?
                }
                other => return Err(HttpClientError::UnsupportedScheme(other.to_string())),
            };
            let (parts, body) = response.into_parts();
            Ok((parts.status, parts.headers, body))
        })
    }
}
