use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bytes::Bytes;
use http::StatusCode;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener as TokioTcpListener;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, oneshot, watch};
use vmux_channel::SpawnSender;

use crate::{HttpRequest, HttpResponder, HttpResponse, IncomingRequest};

struct ConnectionGuard {
    active: Arc<AtomicUsize>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl ConnectionGuard {
    fn new(active: Arc<AtomicUsize>, waker: Arc<Mutex<Option<Waker>>>) -> Self {
        active.fetch_add(1, Ordering::AcqRel);
        Self { active, waker }
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1
            && let Ok(guard) = self.waker.lock()
            && let Some(waker) = guard.as_ref()
        {
            waker.wake_by_ref();
        }
    }
}

#[derive(Clone)]
pub(crate) struct AcceptConfig {
    pub(crate) server_entity: Entity,
    pub(crate) sender: SpawnSender<IncomingRequest>,
    pub(crate) max_body_bytes: usize,
    pub(crate) connection_limit: Option<Arc<Semaphore>>,
    pub(crate) request_timeout: Option<Duration>,
    pub(crate) header_read_timeout: Option<Duration>,
    pub(crate) shutdown: watch::Receiver<bool>,
    pub(crate) active_connections: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
}

pub(crate) trait HttpAccept {
    fn run_accept_loop(
        self,
        listener: TokioTcpListener,
        handle: Handle,
    ) -> impl Future<Output = ()> + Send;
}

trait AcceptConnection {
    fn serve_connection(
        self,
        stream: tokio::net::TcpStream,
        peer_addr: SocketAddr,
    ) -> impl Future<Output = ()> + Send;

    fn wait_draining(shutdown: &mut watch::Receiver<bool>) -> impl Future<Output = bool> + Send;

    fn dispatch_request(
        server_entity: Entity,
        sender: SpawnSender<IncomingRequest>,
        max_body_bytes: usize,
        request_timeout: Option<Duration>,
        peer_addr: SocketAddr,
        request: hyper::Request<Incoming>,
    ) -> impl Future<Output = hyper::Response<Full<Bytes>>> + Send;
}

impl HttpAccept for AcceptConfig {
    async fn run_accept_loop(mut self, listener: TokioTcpListener, handle: Handle) {
        loop {
            tokio::select! {
                biased;
                changed = self.shutdown.changed() => {
                    if changed.is_err() || *self.shutdown.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer_addr)) => {
                            let permit = match &self.connection_limit {
                                Some(semaphore) => match Arc::clone(semaphore).try_acquire_owned() {
                                    Ok(permit) => Some(permit),
                                    Err(_) => {
                                        tracing::debug!(
                                            %peer_addr,
                                            "HTTP connection rejected: max connections reached"
                                        );
                                        drop(stream);
                                        continue;
                                    }
                                },
                                None => None,
                            };
                            let config = self.clone();
                            let guard = ConnectionGuard::new(
                                Arc::clone(&self.active_connections),
                                Arc::clone(&self.drain_waker),
                            );
                            handle.spawn(async move {
                                let _permit = permit;
                                let _guard = guard;
                                config.serve_connection(stream, peer_addr).await;
                            });
                        }
                        Err(error) => {
                            tracing::warn!(%error, "HTTP accept failed");
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    }
                }
            }
        }
    }
}

impl AcceptConnection for AcceptConfig {
    async fn serve_connection(mut self, stream: tokio::net::TcpStream, peer_addr: SocketAddr) {
        let io = TokioIo::new(stream);
        let server_entity = self.server_entity;
        let sender = self.sender.clone();
        let max_body_bytes = self.max_body_bytes;
        let request_timeout = self.request_timeout;
        let service = service_fn(move |request: hyper::Request<Incoming>| {
            let sender = sender.clone();
            async move {
                Ok::<_, Infallible>(
                    Self::dispatch_request(
                        server_entity,
                        sender,
                        max_body_bytes,
                        request_timeout,
                        peer_addr,
                        request,
                    )
                    .await,
                )
            }
        });
        let mut builder = http1::Builder::new();
        if let Some(timeout) = self.header_read_timeout {
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(timeout);
        }
        let mut conn = pin!(builder.serve_connection(io, service));
        tokio::select! {
            result = &mut conn => {
                if let Err(error) = result {
                    tracing::debug!(%error, %peer_addr, "HTTP connection ended with error");
                }
            }
            draining = Self::wait_draining(&mut self.shutdown) => {
                if draining {
                    conn.as_mut().graceful_shutdown();
                    let drain_timeout = self
                        .header_read_timeout
                        .unwrap_or(Duration::from_secs(5));
                    match tokio::time::timeout(drain_timeout, conn).await {
                        Ok(Err(error)) => {
                            tracing::debug!(%error, %peer_addr, "HTTP connection ended during shutdown");
                        }
                        Err(_) => {
                            tracing::debug!(%peer_addr, "HTTP connection drain timed out during shutdown");
                        }
                        Ok(Ok(())) => {}
                    }
                }
            }
        }
    }

    async fn wait_draining(shutdown: &mut watch::Receiver<bool>) -> bool {
        shutdown.wait_for(|draining| *draining).await.is_ok()
    }

    async fn dispatch_request(
        server_entity: Entity,
        sender: SpawnSender<IncomingRequest>,
        max_body_bytes: usize,
        request_timeout: Option<Duration>,
        peer_addr: SocketAddr,
        request: hyper::Request<Incoming>,
    ) -> hyper::Response<Full<Bytes>> {
        let (parts, body) = request.into_parts();
        let deadline =
            request_timeout.and_then(|timeout| tokio::time::Instant::now().checked_add(timeout));
        let read_body = Limited::new(body, max_body_bytes).collect();
        let body_result = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, read_body).await {
                Ok(result) => result,
                Err(_) => {
                    return HttpResponse::text(
                        StatusCode::REQUEST_TIMEOUT,
                        "request body timed out",
                    )
                    .into();
                }
            },
            None => read_body.await,
        };
        let collected = match body_result {
            Ok(collected) => collected.to_bytes().to_vec(),
            Err(error) => {
                if error.downcast_ref::<LengthLimitError>().is_some() {
                    return HttpResponse::text(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "request body too large",
                    )
                    .into();
                }
                return HttpResponse::text(StatusCode::BAD_REQUEST, "failed to read request body")
                    .into();
            }
        };
        let http_request = HttpRequest {
            method: parts.method,
            uri: parts.uri,
            headers: parts.headers,
            body: collected,
            remote_addr: Some(peer_addr),
        };
        let (tx, rx) = oneshot::channel();
        if vmux_channel::SpawnSenderOps(&sender)
            .send((ChildOf(server_entity), http_request, HttpResponder::new(tx)))
            .is_err()
        {
            return HttpResponse::text(StatusCode::SERVICE_UNAVAILABLE, "server shutting down")
                .into();
        }
        let response = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, rx).await {
                Ok(result) => result,
                Err(_) => {
                    return HttpResponse::text(StatusCode::GATEWAY_TIMEOUT, "request timed out")
                        .into();
                }
            },
            None => rx.await,
        };
        match response {
            Ok(response) => response.into(),
            Err(_) => HttpResponse::internal_error("request dropped without response").into(),
        }
    }
}

pub(crate) struct HttpHost;

pub(crate) trait HttpPlatform {
    fn listener_local_addr(listener: &std::net::TcpListener) -> Option<SocketAddr>;

    fn bind_listener(
        listener: Option<std::net::TcpListener>,
        addr: Option<SocketAddr>,
        handle: &Handle,
    ) -> Result<(TokioTcpListener, SocketAddr), String>;

    #[cfg(feature = "client")]
    fn open_client_stream(
        scheme: &str,
        host: &str,
        port: u16,
        connect_timeout: Duration,
        io_timeout: Duration,
        tls: &Arc<rustls::ClientConfig>,
    ) -> Result<ClientStream, String>;

    #[cfg(feature = "client-async")]
    fn get_async(
        connect_timeout: Duration,
        tls: &Arc<rustls::ClientConfig>,
        url: &str,
        headers: &[(String, String)],
    ) -> impl Future<Output = Result<(StatusCode, http::HeaderMap, Incoming), String>> + Send;
}

impl HttpPlatform for HttpHost {
    fn listener_local_addr(listener: &std::net::TcpListener) -> Option<SocketAddr> {
        listener.local_addr().ok()
    }

    fn bind_listener(
        listener: Option<std::net::TcpListener>,
        addr: Option<SocketAddr>,
        handle: &Handle,
    ) -> Result<(TokioTcpListener, SocketAddr), String> {
        let std_listener = if let Some(listener) = listener {
            listener
        } else if let Some(addr) = addr {
            std::net::TcpListener::bind(addr)
                .map_err(|error| format!("failed to bind {addr}: {error}"))?
        } else {
            return Err("HTTP server listener already consumed".to_string());
        };
        std_listener
            .set_nonblocking(true)
            .map_err(|error| format!("failed to set nonblocking listener: {error}"))?;
        let local_addr = std_listener
            .local_addr()
            .map_err(|error| format!("failed to read listener local address: {error}"))?;
        let _guard = handle.enter();
        let listener = TokioTcpListener::from_std(std_listener)
            .map_err(|error| format!("failed to register tokio TCP listener: {error}"))?;
        Ok((listener, local_addr))
    }

    #[cfg(feature = "client")]
    fn open_client_stream(
        scheme: &str,
        host: &str,
        port: u16,
        connect_timeout: Duration,
        io_timeout: Duration,
        tls: &Arc<rustls::ClientConfig>,
    ) -> Result<ClientStream, String> {
        let addrs: Vec<SocketAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(host, port))
            .map_err(|error| format!("DNS resolution failed for {host}:{port}: {error}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("no addresses resolved for {host}:{port}"));
        }
        let mut last_error = None;
        let mut connected = None;
        for addr in addrs {
            match std::net::TcpStream::connect_timeout(&addr, connect_timeout) {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let tcp = connected.ok_or_else(|| {
            format!(
                "failed to connect to {host}:{port}: {}",
                last_error
                    .map(|error| error.to_string())
                    .unwrap_or_else(|| "unknown error".into())
            )
        })?;
        let _ = tcp.set_read_timeout(Some(io_timeout));
        let _ = tcp.set_write_timeout(Some(io_timeout));
        match scheme {
            "http" => Ok(ClientStream::Plain(tcp)),
            "https" => {
                let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
                    .map_err(|_| format!("invalid TLS server name '{host}'"))?;
                let conn = rustls::ClientConnection::new(Arc::clone(tls), server_name)
                    .map_err(|error| error.to_string())?;
                Ok(ClientStream::Tls(Box::new(rustls::StreamOwned::new(
                    conn, tcp,
                ))))
            }
            other => Err(format!("unsupported URL scheme '{other}'")),
        }
    }

    #[cfg(feature = "client-async")]
    async fn get_async(
        connect_timeout: Duration,
        tls: &Arc<rustls::ClientConfig>,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(StatusCode, http::HeaderMap, Incoming), String> {
        let parsed = url::Url::parse(url).map_err(|error| error.to_string())?;
        let host = parsed
            .host_str()
            .ok_or_else(|| "HTTP URL missing host".to_string())?
            .to_string();
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| "unsupported URL scheme".to_string())?;
        let tcp = tokio::time::timeout(
            connect_timeout,
            tokio::net::TcpStream::connect((host.as_str(), port)),
        )
        .await
        .map_err(|_| "HTTP connect timed out".to_string())?
        .map_err(|error| error.to_string())?;
        let path = match parsed.query() {
            Some(query) => format!("{}?{query}", parsed.path()),
            None => parsed.path().to_string(),
        };
        let host_header = match parsed.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.clone(),
        };
        let mut builder = hyper::Request::builder()
            .method(http::Method::GET)
            .uri(path)
            .header(http::header::HOST, host_header);
        for (name, value) in headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let req = builder
            .body(Full::new(Bytes::new()))
            .map_err(|error| error.to_string())?;
        let response = match parsed.scheme() {
            "http" => {
                let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
                    .await
                    .map_err(|error| error.to_string())?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                sender
                    .send_request(req)
                    .await
                    .map_err(|error| error.to_string())?
            }
            "https" => {
                let server_name = rustls::pki_types::ServerName::try_from(host)
                    .map_err(|_| "invalid TLS server name".to_string())?;
                let tls_stream = tokio_rustls::TlsConnector::from(Arc::clone(tls))
                    .connect(server_name, tcp)
                    .await
                    .map_err(|error| error.to_string())?;
                let (mut sender, conn) =
                    hyper::client::conn::http1::handshake(TokioIo::new(tls_stream))
                        .await
                        .map_err(|error| error.to_string())?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                sender
                    .send_request(req)
                    .await
                    .map_err(|error| error.to_string())?
            }
            other => return Err(format!("unsupported URL scheme '{other}'")),
        };
        let (parts, body) = response.into_parts();
        Ok((parts.status, parts.headers, body))
    }
}

#[cfg(feature = "client")]
pub(crate) enum ClientStream {
    Plain(std::net::TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>>),
}

#[cfg(feature = "client")]
impl std::io::Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

#[cfg(feature = "client")]
impl std::io::Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}
