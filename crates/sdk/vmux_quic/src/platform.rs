use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bytes::Bytes;
use quinn::crypto::rustls::HandshakeData;
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream, ServerConfig};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use vmux_channel::MessageSender;
use vmux_task::TokioTask;
use vmux_transport::framing::LengthPrefixed;

use crate::peer::{HandshakeOutcome, IncomingAttempt, PeerClosed, PeerStreams, QuicFrameReceived};

struct TaskGuard {
    active: Arc<AtomicUsize>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl TaskGuard {
    fn new(active: &Arc<AtomicUsize>, waker: &Arc<Mutex<Option<Waker>>>) -> Self {
        active.fetch_add(1, Ordering::AcqRel);
        Self {
            active: Arc::clone(active),
            waker: Arc::clone(waker),
        }
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1
            && let Ok(guard) = self.waker.lock()
            && let Some(waker) = guard.as_ref()
        {
            waker.wake_by_ref();
        }
    }
}

pub(crate) struct HandshakeTaskConfig {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) runtime: Handle,
    pub(crate) timeout: Duration,
    pub(crate) active_tasks: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
}

pub(crate) struct PeerTaskConfig {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) runtime: Handle,
    pub(crate) active_tasks: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
    pub(crate) framed_streams: bool,
    pub(crate) max_frame_bytes: usize,
}

pub(crate) struct QuicHost;

pub(crate) trait QuicPlatform {
    fn bind_endpoint(
        endpoint: Option<Endpoint>,
        addr: Option<SocketAddr>,
        config: Option<ServerConfig>,
        handle: &Handle,
    ) -> Result<(Endpoint, SocketAddr), String>;

    fn accept_loop(
        server: Entity,
        endpoint: Endpoint,
        sender: MessageSender<IncomingAttempt>,
        shutdown: watch::Receiver<bool>,
    ) -> impl Future<Output = ()> + Send;

    fn spawn_handshake(
        config: HandshakeTaskConfig,
        incoming: Incoming,
        sender: MessageSender<HandshakeOutcome>,
    ) -> TokioTask;

    fn spawn_peer(
        config: PeerTaskConfig,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        open_bi_rx: mpsc::Receiver<Bytes>,
        frames: MessageSender<QuicFrameReceived>,
        closed: MessageSender<PeerClosed>,
    ) -> TokioTask;

    fn alpn_of(connection: &Connection) -> Option<Vec<u8>>;
}

trait QuicStreamLoops {
    fn write_open_bi(
        connection: Connection,
        max_frame_bytes: usize,
        payload: Bytes,
    ) -> impl Future<Output = ()> + Send;

    #[allow(clippy::too_many_arguments)]
    fn drive_framed(
        server: Entity,
        peer: Entity,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        open_bi_rx: mpsc::Receiver<Bytes>,
        max_frame_bytes: usize,
        frames: MessageSender<QuicFrameReceived>,
        closed: MessageSender<PeerClosed>,
        guard: TaskGuard,
    ) -> impl Future<Output = ()> + Send;

    fn watch_close(
        server: Entity,
        peer: Entity,
        connection: Connection,
        closed: MessageSender<PeerClosed>,
        guard: TaskGuard,
    ) -> impl Future<Output = ()> + Send;

    fn write_stream(
        stream_id: u64,
        send_stream: SendStream,
        outbound: mpsc::Receiver<Bytes>,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        max_frame_bytes: usize,
    ) -> impl Future<Output = ()> + Send;

    #[allow(clippy::too_many_arguments)]
    fn read_stream(
        server: Entity,
        peer: Entity,
        stream_id: u64,
        recv_stream: RecvStream,
        connection: Connection,
        max_frame_bytes: usize,
        frames: MessageSender<QuicFrameReceived>,
        streams: Arc<Mutex<PeerStreams>>,
    ) -> impl Future<Output = ()> + Send;

    fn close_reason(connection: &Connection) -> String;
}

impl QuicPlatform for QuicHost {
    fn bind_endpoint(
        endpoint: Option<Endpoint>,
        addr: Option<SocketAddr>,
        config: Option<ServerConfig>,
        handle: &Handle,
    ) -> Result<(Endpoint, SocketAddr), String> {
        let endpoint = if let Some(endpoint) = endpoint {
            endpoint
        } else if let (Some(addr), Some(config)) = (addr, config) {
            let _guard = handle.enter();
            Endpoint::server(config, addr)
                .map_err(|error| format!("failed to bind {addr}: {error}"))?
        } else {
            return Err("QUIC server endpoint already consumed".to_string());
        };
        let local_addr = endpoint
            .local_addr()
            .map_err(|error| format!("failed to read endpoint local address: {error}"))?;
        Ok((endpoint, local_addr))
    }

    async fn accept_loop(
        server: Entity,
        endpoint: Endpoint,
        sender: MessageSender<IncomingAttempt>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        loop {
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                accepted = endpoint.accept() => {
                    let Some(incoming) = accepted else {
                        break;
                    };
                    match vmux_channel::MessageSenderOps(&sender).send(IncomingAttempt {
                        server,
                        incoming: Some(incoming),
                    }) {
                        Ok(()) => {}
                        Err(error)
                            if error.kind() == vmux_channel::ChannelSendErrorKind::Full =>
                        {
                            if let Some(incoming) = error.into_inner().incoming.take() {
                                incoming.refuse();
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }

    fn spawn_handshake(
        config: HandshakeTaskConfig,
        incoming: Incoming,
        sender: MessageSender<HandshakeOutcome>,
    ) -> TokioTask {
        let guard = TaskGuard::new(&config.active_tasks, &config.drain_waker);
        TokioTask::spawn(&config.runtime, async move {
            let _guard = guard;
            let result = match tokio::time::timeout(config.timeout, incoming).await {
                Ok(Ok(connection)) => Ok(connection),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("QUIC handshake timed out".to_string()),
            };
            let _ = vmux_channel::MessageSenderOps(&sender).send(HandshakeOutcome {
                server: config.server,
                peer: config.peer,
                result: Some(result),
            });
        })
    }

    fn spawn_peer(
        config: PeerTaskConfig,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        open_bi_rx: mpsc::Receiver<Bytes>,
        frames: MessageSender<QuicFrameReceived>,
        closed: MessageSender<PeerClosed>,
    ) -> TokioTask {
        let guard = TaskGuard::new(&config.active_tasks, &config.drain_waker);
        if config.framed_streams {
            TokioTask::spawn(
                &config.runtime,
                Self::drive_framed(
                    config.server,
                    config.peer,
                    connection,
                    streams,
                    open_bi_rx,
                    config.max_frame_bytes,
                    frames,
                    closed,
                    guard,
                ),
            )
        } else {
            TokioTask::spawn(
                &config.runtime,
                Self::watch_close(config.server, config.peer, connection, closed, guard),
            )
        }
    }

    fn alpn_of(connection: &Connection) -> Option<Vec<u8>> {
        connection
            .handshake_data()?
            .downcast::<HandshakeData>()
            .ok()?
            .protocol
    }
}

impl QuicStreamLoops for QuicHost {
    async fn write_open_bi(connection: Connection, max_frame_bytes: usize, payload: Bytes) {
        let Ok((mut send_stream, _recv_stream)) = connection.open_bi().await else {
            return;
        };
        let codec = LengthPrefixed::new(max_frame_bytes);
        if codec.write(&mut send_stream, &payload).await.is_ok() {
            let _ = send_stream.finish();
        }
    }

    async fn drive_framed(
        server: Entity,
        peer: Entity,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        mut open_bi_rx: mpsc::Receiver<Bytes>,
        max_frame_bytes: usize,
        frames: MessageSender<QuicFrameReceived>,
        closed: MessageSender<PeerClosed>,
        _guard: TaskGuard,
    ) {
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = connection.closed() => break,
                Some(payload) = open_bi_rx.recv() => {
                    tasks.spawn(Self::write_open_bi(
                        connection.clone(),
                        max_frame_bytes,
                        payload,
                    ));
                }
                accepted = connection.accept_bi() => {
                    match accepted {
                        Ok((send_stream, recv_stream)) => {
                            let stream_id = u64::from(recv_stream.id());
                            let (out_tx, out_rx) = mpsc::channel(64);
                            if let Ok(mut registry) = streams.lock() {
                                registry.insert(stream_id, out_tx);
                            }
                            let write_streams = Arc::clone(&streams);
                            let write_conn = connection.clone();
                            let read_streams = Arc::clone(&streams);
                            tasks.spawn(Self::write_stream(
                                stream_id,
                                send_stream,
                                out_rx,
                                write_conn,
                                write_streams,
                                max_frame_bytes,
                            ));
                            tasks.spawn(Self::read_stream(
                                server,
                                peer,
                                stream_id,
                                recv_stream,
                                connection.clone(),
                                max_frame_bytes,
                                frames.clone(),
                                read_streams,
                            ));
                        }
                        Err(_) => break,
                    }
                }
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            }
        }
        if let Ok(mut registry) = streams.lock() {
            registry.clear();
        }
        tasks.abort_all();
        let _ = vmux_channel::MessageSenderOps(&closed).send(PeerClosed {
            server,
            peer,
            reason: Self::close_reason(&connection),
        });
    }

    async fn watch_close(
        server: Entity,
        peer: Entity,
        connection: Connection,
        closed: MessageSender<PeerClosed>,
        _guard: TaskGuard,
    ) {
        let error = connection.closed().await;
        let _ = vmux_channel::MessageSenderOps(&closed).send(PeerClosed {
            server,
            peer,
            reason: error.to_string(),
        });
    }

    async fn write_stream(
        stream_id: u64,
        mut send_stream: SendStream,
        mut outbound: mpsc::Receiver<Bytes>,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        max_frame_bytes: usize,
    ) {
        let codec = LengthPrefixed::new(max_frame_bytes);
        loop {
            tokio::select! {
                biased;
                _ = connection.closed() => break,
                _ = send_stream.stopped() => break,
                frame = outbound.recv() => {
                    let Some(payload) = frame else {
                        let _ = send_stream.finish();
                        break;
                    };
                    if codec.write(&mut send_stream, &payload).await.is_err() {
                        break;
                    }
                }
            }
        }
        if let Ok(mut registry) = streams.lock() {
            registry.remove(stream_id);
        }
    }

    async fn read_stream(
        server: Entity,
        peer: Entity,
        stream_id: u64,
        mut recv_stream: RecvStream,
        connection: Connection,
        max_frame_bytes: usize,
        frames: MessageSender<QuicFrameReceived>,
        streams: Arc<Mutex<PeerStreams>>,
    ) {
        let codec = LengthPrefixed::new(max_frame_bytes);
        let mut delivered = false;
        loop {
            let body = match codec.read(&mut recv_stream).await {
                Ok(Some(body)) => body,
                Ok(None) => break,
                Err(_) => {
                    delivered = false;
                    break;
                }
            };
            let mut pending = QuicFrameReceived {
                server,
                peer,
                stream_id,
                payload: Bytes::from(body),
            };
            let mut failed = false;
            loop {
                match vmux_channel::MessageSenderOps(&frames).send(pending) {
                    Ok(()) => break,
                    Err(error) if error.kind() == vmux_channel::ChannelSendErrorKind::Full => {
                        pending = error.into_inner();
                        tokio::select! {
                            biased;
                            _ = connection.closed() => {
                                failed = true;
                                break;
                            }
                            _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                        }
                    }
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                delivered = false;
                break;
            }
            delivered = true;
        }
        if !delivered && let Ok(mut registry) = streams.lock() {
            registry.remove(stream_id);
        }
    }

    fn close_reason(connection: &Connection) -> String {
        connection
            .close_reason()
            .map(|error| error.to_string())
            .unwrap_or_else(|| "closed".to_string())
    }
}
