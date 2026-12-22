use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bytes::Bytes;
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use vmux_channel::{ChannelSendErrorKind, MessageSender};
use vmux_transport::framing::LengthPrefixed;

use crate::peer::{HandshakeOutcome, IncomingAttempt, PeerClosed, PeerStreams, QuicFrameReceived};

pub(crate) struct TaskGuard {
    active: Arc<AtomicUsize>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl TaskGuard {
    pub(crate) fn new(active: &Arc<AtomicUsize>, waker: &Arc<Mutex<Option<Waker>>>) -> Self {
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

pub(crate) struct AcceptTask {
    pub(crate) server: Entity,
    pub(crate) endpoint: Endpoint,
    pub(crate) sender: MessageSender<IncomingAttempt>,
    pub(crate) shutdown: watch::Receiver<bool>,
}

impl AcceptTask {
    pub(crate) async fn run(mut self) {
        loop {
            tokio::select! {
                biased;
                changed = self.shutdown.changed() => {
                    if changed.is_err() || *self.shutdown.borrow() {
                        break;
                    }
                }
                accepted = self.endpoint.accept() => {
                    let Some(incoming) = accepted else {
                        break;
                    };
                    match self.sender.send(IncomingAttempt {
                        server: self.server,
                        incoming: Some(incoming),
                    }) {
                        Ok(()) => {}
                        Err(error) if error.kind() == ChannelSendErrorKind::Full => {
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
}

pub(crate) struct HandshakeTask {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) timeout: Duration,
    pub(crate) incoming: Incoming,
    pub(crate) sender: MessageSender<HandshakeOutcome>,
    pub(crate) guard: TaskGuard,
}

impl HandshakeTask {
    pub(crate) async fn run(self) {
        let _guard = self.guard;
        let result = match tokio::time::timeout(self.timeout, self.incoming).await {
            Ok(Ok(connection)) => Ok(connection),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("QUIC handshake timed out".to_string()),
        };
        let _ = self.sender.send(HandshakeOutcome {
            server: self.server,
            peer: self.peer,
            result: Some(result),
        });
    }
}

pub(crate) struct PeerTask {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) connection: Connection,
    pub(crate) streams: Arc<Mutex<PeerStreams>>,
    pub(crate) open_bi_rx: mpsc::Receiver<Bytes>,
    pub(crate) framed_streams: bool,
    pub(crate) max_frame_bytes: usize,
    pub(crate) frames: MessageSender<QuicFrameReceived>,
    pub(crate) closed: MessageSender<PeerClosed>,
    pub(crate) guard: TaskGuard,
}

impl PeerTask {
    pub(crate) async fn run(mut self) {
        let _guard = self.guard;
        if !self.framed_streams {
            let error = self.connection.closed().await;
            let _ = self.closed.send(PeerClosed {
                server: self.server,
                peer: self.peer,
                reason: error.to_string(),
            });
            return;
        }
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = self.connection.closed() => break,
                Some(payload) = self.open_bi_rx.recv() => {
                    tasks.spawn(StreamWriter::open_bi(
                        self.connection.clone(),
                        self.max_frame_bytes,
                        payload,
                    ));
                }
                accepted = self.connection.accept_bi() => {
                    match accepted {
                        Ok((send_stream, recv_stream)) => {
                            let stream_id = u64::from(recv_stream.id());
                            let (out_tx, out_rx) = mpsc::channel(64);
                            if let Ok(mut registry) = self.streams.lock() {
                                registry.insert(stream_id, out_tx);
                            }
                            let writer = StreamWriter {
                                stream_id,
                                send_stream,
                                outbound: out_rx,
                                connection: self.connection.clone(),
                                streams: Arc::clone(&self.streams),
                                max_frame_bytes: self.max_frame_bytes,
                            };
                            let reader = StreamReader {
                                server: self.server,
                                peer: self.peer,
                                stream_id,
                                recv_stream,
                                connection: self.connection.clone(),
                                max_frame_bytes: self.max_frame_bytes,
                                frames: self.frames.clone(),
                                streams: Arc::clone(&self.streams),
                            };
                            tasks.spawn(writer.run());
                            tasks.spawn(reader.run());
                        }
                        Err(_) => break,
                    }
                }
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            }
        }
        if let Ok(mut registry) = self.streams.lock() {
            registry.clear();
        }
        tasks.abort_all();
        let reason = self
            .connection
            .close_reason()
            .map(|error| error.to_string())
            .unwrap_or_else(|| "closed".to_string());
        let _ = self.closed.send(PeerClosed {
            server: self.server,
            peer: self.peer,
            reason,
        });
    }
}

struct StreamWriter {
    stream_id: u64,
    send_stream: SendStream,
    outbound: mpsc::Receiver<Bytes>,
    connection: Connection,
    streams: Arc<Mutex<PeerStreams>>,
    max_frame_bytes: usize,
}

impl StreamWriter {
    async fn open_bi(connection: Connection, max_frame_bytes: usize, payload: Bytes) {
        let Ok((mut send_stream, _recv_stream)) = connection.open_bi().await else {
            return;
        };
        let codec = LengthPrefixed::new(max_frame_bytes);
        if codec.write(&mut send_stream, &payload).await.is_ok() {
            let _ = send_stream.finish();
        }
    }

    async fn run(mut self) {
        let codec = LengthPrefixed::new(self.max_frame_bytes);
        loop {
            tokio::select! {
                biased;
                _ = self.connection.closed() => break,
                _ = self.send_stream.stopped() => break,
                frame = self.outbound.recv() => {
                    let Some(payload) = frame else {
                        let _ = self.send_stream.finish();
                        break;
                    };
                    if codec.write(&mut self.send_stream, &payload).await.is_err() {
                        break;
                    }
                }
            }
        }
        if let Ok(mut registry) = self.streams.lock() {
            registry.remove(self.stream_id);
        }
    }
}

struct StreamReader {
    server: Entity,
    peer: Entity,
    stream_id: u64,
    recv_stream: RecvStream,
    connection: Connection,
    max_frame_bytes: usize,
    frames: MessageSender<QuicFrameReceived>,
    streams: Arc<Mutex<PeerStreams>>,
}

impl StreamReader {
    async fn run(mut self) {
        let codec = LengthPrefixed::new(self.max_frame_bytes);
        let mut delivered = false;
        loop {
            let body = match codec.read(&mut self.recv_stream).await {
                Ok(Some(body)) => body,
                Ok(None) => break,
                Err(_) => {
                    delivered = false;
                    break;
                }
            };
            let mut pending = QuicFrameReceived {
                server: self.server,
                peer: self.peer,
                stream_id: self.stream_id,
                payload: Bytes::from(body),
            };
            let mut failed = false;
            loop {
                match self.frames.send(pending) {
                    Ok(()) => break,
                    Err(error) if error.kind() == ChannelSendErrorKind::Full => {
                        pending = error.into_inner();
                        tokio::select! {
                            biased;
                            _ = self.connection.closed() => {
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
        if !delivered && let Ok(mut registry) = self.streams.lock() {
            registry.remove(self.stream_id);
        }
    }
}
