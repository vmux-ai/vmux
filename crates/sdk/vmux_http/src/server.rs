use std::convert::Infallible;
use std::future::{Future, IntoFuture};
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bytes::Bytes;
use http::StatusCode;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener as TokioTcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tokio::time::{self, Instant as TokioInstant};
use vmux_ecs::channel::{ChannelWake, SpawnQueue, SpawnSender};
use vmux_ecs::{AsyncRuntime, AsyncTaskHandle};
use vmux_ecs::{ShutdownPhase, ShutdownState};

use crate::{
    Call, HttpServerError, IncomingRequest, ReplyChannel, Request, Response, Runtime, Server,
    ServerBound, ServerRuntime,
};

#[derive(SystemParam)]
pub(crate) struct ServerLauncher<'w, 's> {
    default_runtime: Option<Res<'w, Runtime>>,
    shared_runtime: Option<Res<'w, AsyncRuntime>>,
    wake: Option<Res<'w, ChannelWake>>,
    shutdown: Option<Res<'w, ShutdownState>>,
    commands: Commands<'w, 's>,
}

impl ServerLauncher<'_, '_> {
    pub(crate) fn is_draining(&self) -> bool {
        self.shutdown
            .as_deref()
            .is_some_and(|state| state.phase != ShutdownPhase::Running)
    }

    pub(crate) fn launch(&mut self, entity: Entity, server: &mut Server) {
        let bound = (|| -> Result<(Handle, TokioTcpListener, SocketAddr), String> {
            let handle = if let Some(handle) = &server.runtime {
                handle.clone()
            } else if let Some(runtime) = self.default_runtime.as_deref() {
                runtime.0.clone()
            } else if let Some(runtime) = self.shared_runtime.as_deref() {
                runtime.handle.clone()
            } else {
                Handle::try_current()
                    .map_err(|_| "no tokio runtime available for HTTP server".to_string())?
            };
            let std_listener = if let Some(listener) = server.listener.take() {
                listener
            } else if let Some(addr) = server.addr {
                StdTcpListener::bind(addr)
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
            Ok((handle, listener, local_addr))
        })();
        let (handle, listener, local_addr) = match bound {
            Ok(bound) => bound,
            Err(message) => {
                self.commands
                    .entity(entity)
                    .insert(HttpServerError(message));
                return;
            }
        };
        let (sender, receiver) =
            SpawnQueue::<IncomingRequest>::bounded(Server::DEFAULT_REQUEST_QUEUE_CAPACITY);
        let drain_waker = Arc::new(Mutex::new(self.wake.as_ref().map(|wake| wake.0.clone())));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let connection_limit = server
            .max_connections
            .map(|limit| Arc::new(Semaphore::new(limit.max(1))));
        let accept = AcceptLoop {
            server_entity: entity,
            listener,
            handle: handle.clone(),
            sender,
            max_body_bytes: server.max_body_bytes,
            connection_limit,
            request_timeout: server.request_timeout,
            header_read_timeout: server.header_read_timeout,
            shutdown: shutdown_rx,
            active_connections: Arc::clone(&active_connections),
            drain_waker: Arc::clone(&drain_waker),
        };
        let accept_task = AsyncTaskHandle::from(handle.spawn(accept.into_future()));
        self.commands.entity(entity).insert((
            ServerBound(local_addr),
            receiver,
            ServerRuntime {
                accept_task: Some(accept_task),
                shutdown: shutdown_tx,
                active_connections,
                drain_waker,
            },
        ));
    }
}

struct ConnectionGuard {
    active: Arc<AtomicUsize>,
    waker: Arc<Mutex<Option<Waker>>>,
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

struct AcceptLoop {
    server_entity: Entity,
    listener: TokioTcpListener,
    handle: Handle,
    sender: SpawnSender<IncomingRequest>,
    max_body_bytes: usize,
    connection_limit: Option<Arc<Semaphore>>,
    request_timeout: Option<Duration>,
    header_read_timeout: Option<Duration>,
    shutdown: watch::Receiver<bool>,
    active_connections: Arc<AtomicUsize>,
    drain_waker: Arc<Mutex<Option<Waker>>>,
}

impl IntoFuture for AcceptLoop {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            loop {
                tokio::select! {
                    biased;
                    changed = self.shutdown.changed() => {
                        if changed.is_err() || *self.shutdown.borrow() {
                            break;
                        }
                    }
                    accepted = self.listener.accept() => {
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
                                self.active_connections.fetch_add(1, Ordering::AcqRel);
                                let guard = ConnectionGuard {
                                    active: Arc::clone(&self.active_connections),
                                    waker: Arc::clone(&self.drain_waker),
                                };
                                let connection = ConnectionTask {
                                    server_entity: self.server_entity,
                                    sender: self.sender.clone(),
                                    max_body_bytes: self.max_body_bytes,
                                    request_timeout: self.request_timeout,
                                    header_read_timeout: self.header_read_timeout,
                                    shutdown: self.shutdown.clone(),
                                    stream,
                                    peer_addr,
                                };
                                self.handle.spawn(async move {
                                    let _permit = permit;
                                    let _guard = guard;
                                    connection.await;
                                });
                            }
                            Err(error) => {
                                tracing::warn!(%error, "HTTP accept failed");
                                time::sleep(Duration::from_millis(10)).await;
                            }
                        }
                    }
                }
            }
        })
    }
}

struct ConnectionTask {
    server_entity: Entity,
    sender: SpawnSender<IncomingRequest>,
    max_body_bytes: usize,
    request_timeout: Option<Duration>,
    header_read_timeout: Option<Duration>,
    shutdown: watch::Receiver<bool>,
    stream: TcpStream,
    peer_addr: SocketAddr,
}

impl IntoFuture for ConnectionTask {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let peer_addr = self.peer_addr;
            let io = TokioIo::new(self.stream);
            let server_entity = self.server_entity;
            let sender = self.sender.clone();
            let max_body_bytes = self.max_body_bytes;
            let request_timeout = self.request_timeout;
            let service = service_fn(move |request: hyper::Request<Incoming>| {
                let task = RequestTask {
                    server_entity,
                    sender: sender.clone(),
                    max_body_bytes,
                    request_timeout,
                    peer_addr,
                    request,
                };
                async move { Ok::<_, Infallible>(task.await) }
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
                draining = async { self.shutdown.wait_for(|draining| *draining).await.is_ok() } => {
                    if draining {
                        conn.as_mut().graceful_shutdown();
                        let drain_timeout = self
                            .header_read_timeout
                            .unwrap_or(Duration::from_secs(5));
                        match time::timeout(drain_timeout, conn).await {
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
        })
    }
}

struct RequestTask {
    server_entity: Entity,
    sender: SpawnSender<IncomingRequest>,
    max_body_bytes: usize,
    request_timeout: Option<Duration>,
    peer_addr: SocketAddr,
    request: hyper::Request<Incoming>,
}

impl IntoFuture for RequestTask {
    type Output = hyper::Response<Full<Bytes>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (parts, body) = self.request.into_parts();
            let deadline = self
                .request_timeout
                .and_then(|timeout| TokioInstant::now().checked_add(timeout));
            let read_body = Limited::new(body, self.max_body_bytes).collect();
            let body_result = match deadline {
                Some(deadline) => match time::timeout_at(deadline, read_body).await {
                    Ok(result) => result,
                    Err(_) => {
                        return Response::from((
                            StatusCode::REQUEST_TIMEOUT,
                            "request body timed out",
                        ))
                        .into();
                    }
                },
                None => read_body.await,
            };
            let collected = match body_result {
                Ok(collected) => collected.to_bytes().to_vec(),
                Err(error) => {
                    if error.downcast_ref::<LengthLimitError>().is_some() {
                        return Response::from((
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "request body too large",
                        ))
                        .into();
                    }
                    return Response::from((
                        StatusCode::BAD_REQUEST,
                        "failed to read request body",
                    ))
                    .into();
                }
            };
            let http_request = Call(Request {
                method: parts.method,
                uri: parts.uri,
                headers: parts.headers,
                body: collected,
                remote_addr: Some(self.peer_addr),
            });
            let ReplyChannel {
                responder,
                receiver: rx,
            } = ReplyChannel::default();
            if self
                .sender
                .send((ChildOf(self.server_entity), http_request, responder))
                .is_err()
            {
                return Response::from((StatusCode::SERVICE_UNAVAILABLE, "server shutting down"))
                    .into();
            }
            let response = match deadline {
                Some(deadline) => match time::timeout_at(deadline, rx).await {
                    Ok(result) => result,
                    Err(_) => {
                        return Response::from((StatusCode::GATEWAY_TIMEOUT, "request timed out"))
                            .into();
                    }
                },
                None => rx.await,
            };
            match response {
                Ok(response) => response.into(),
                Err(_) => Response::from((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "request dropped without response",
                ))
                .into(),
            }
        })
    }
}
