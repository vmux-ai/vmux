use std::net::{IpAddr, SocketAddr};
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

#[derive(Component)]
pub(crate) struct ServerRuntime {
    pub(crate) endpoint: Endpoint,
    pub(crate) runtime: Handle,
    pub(crate) accept_task: Option<TokioTask>,
    pub(crate) shutdown: watch::Sender<bool>,
    pub(crate) active_tasks: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
    pub(crate) max_peers: usize,
    pub(crate) max_frame_bytes: usize,
    pub(crate) handshake_timeout: Duration,
    pub(crate) framed_streams: bool,
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.accept_task.take() {
            vmux_task::TokioTaskOps(&task).abort();
        }
        PeerDriver::stop_endpoint(&self.endpoint);
        PeerDriver::close_endpoint(&self.endpoint);
    }
}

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

pub(crate) struct RuntimeSpawner<'a>(pub(crate) &'a ServerRuntime);

impl RuntimeSpawner<'_> {
    pub(crate) fn spawn_handshake(
        &self,
        server: Entity,
        peer: Entity,
        incoming: Incoming,
        sender: MessageSender<HandshakeOutcome>,
    ) -> TokioTask {
        let guard = TaskGuard::new(&self.0.active_tasks, &self.0.drain_waker);
        let timeout = self.0.handshake_timeout;
        TokioTask::spawn(&self.0.runtime, async move {
            let _guard = guard;
            let result = match tokio::time::timeout(timeout, incoming).await {
                Ok(Ok(connection)) => Ok(connection),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("QUIC handshake timed out".to_string()),
            };
            let _ = vmux_channel::MessageSenderOps(&sender).send(HandshakeOutcome {
                server,
                peer,
                result: Some(result),
            });
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_peer_driver(
        &self,
        server: Entity,
        peer: Entity,
        connection: Connection,
        streams: Arc<Mutex<PeerStreams>>,
        open_bi_rx: mpsc::Receiver<Bytes>,
        frames: MessageSender<QuicFrameReceived>,
        closed: MessageSender<PeerClosed>,
    ) -> TokioTask {
        let guard = TaskGuard::new(&self.0.active_tasks, &self.0.drain_waker);
        if self.0.framed_streams {
            let max_frame_bytes = self.0.max_frame_bytes;
            TokioTask::spawn(
                &self.0.runtime,
                PeerDriver::drive_framed(
                    server,
                    peer,
                    connection,
                    streams,
                    open_bi_rx,
                    max_frame_bytes,
                    frames,
                    closed,
                    guard,
                ),
            )
        } else {
            TokioTask::spawn(
                &self.0.runtime,
                PeerDriver::watch_close(server, peer, connection, closed, guard),
            )
        }
    }
}

pub(crate) struct PeerDriver;

impl PeerDriver {
    pub(crate) fn endpoint_local_addr(endpoint: &Endpoint) -> Option<SocketAddr> {
        endpoint.local_addr().ok()
    }

    pub(crate) fn bind_endpoint(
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

    pub(crate) fn stop_endpoint(endpoint: &Endpoint) {
        endpoint.set_server_config(None);
    }

    pub(crate) fn close_endpoint(endpoint: &Endpoint) {
        endpoint.close(0u32.into(), b"server stopped");
    }

    pub(crate) fn incoming_remote_ip(incoming: &Incoming) -> IpAddr {
        incoming.remote_address().ip()
    }

    pub(crate) fn refuse_incoming(incoming: Incoming) {
        incoming.refuse();
    }

    pub(crate) fn connection_remote_addr(connection: &Connection) -> SocketAddr {
        connection.remote_address()
    }

    pub(crate) fn close_connection(connection: &Connection, code: u32, reason: &[u8]) {
        connection.close(code.into(), reason);
    }

    pub(crate) fn is_connection_closed(connection: &Connection) -> bool {
        connection.close_reason().is_some()
    }

    async fn write_open_bi(self, connection: Connection, max_frame_bytes: usize, payload: Bytes) {
        let Ok((mut send_stream, _recv_stream)) = connection.open_bi().await else {
            return;
        };
        let codec = LengthPrefixed::new(max_frame_bytes);
        if codec.write(&mut send_stream, &payload).await.is_ok() {
            let _ = send_stream.finish();
        }
    }

    pub(crate) async fn accept_loop(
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

    #[allow(clippy::too_many_arguments)]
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
                    tasks.spawn(Self.write_open_bi(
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
                            tasks.spawn(Self.read_stream(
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

    #[allow(clippy::too_many_arguments)]
    async fn read_stream(
        self,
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

    pub(crate) fn alpn_of(connection: &Connection) -> Option<Vec<u8>> {
        connection
            .handshake_data()?
            .downcast::<HandshakeData>()
            .ok()?
            .protocol
    }

    fn close_reason(connection: &Connection) -> String {
        connection
            .close_reason()
            .map(|error| error.to_string())
            .unwrap_or_else(|| "closed".to_string())
    }
}
