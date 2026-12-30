use std::collections::BTreeMap;
use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bytes::Bytes;
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use vmux_ecs::channel::{ChannelSendErrorKind, MessageSender};

use crate::framing::{LengthPrefixed, LengthPrefixedRead, LengthPrefixedWrite};

use super::peer::{HandshakeOutcome, IncomingAttempt, PeerClosed, QuicFrameReceived};

pub(super) struct TaskGuard {
    active: Arc<AtomicUsize>,
    waker: watch::Sender<Option<Waker>>,
}

impl From<(&Arc<AtomicUsize>, &watch::Sender<Option<Waker>>)> for TaskGuard {
    fn from((active, waker): (&Arc<AtomicUsize>, &watch::Sender<Option<Waker>>)) -> Self {
        active.fetch_add(1, Ordering::AcqRel);
        Self {
            active: Arc::clone(active),
            waker: waker.clone(),
        }
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1
            && let Some(waker) = self.waker.borrow().as_ref()
        {
            waker.wake_by_ref();
        }
    }
}

pub(super) struct AcceptTask {
    pub(super) server: Entity,
    pub(super) endpoint: Endpoint,
    pub(super) sender: MessageSender<IncomingAttempt>,
    pub(super) shutdown: watch::Receiver<bool>,
}

impl IntoFuture for AcceptTask {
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
        })
    }
}

pub(super) struct HandshakeTask {
    pub(super) server: Entity,
    pub(super) peer: Entity,
    pub(super) timeout: Duration,
    pub(super) incoming: Incoming,
    pub(super) sender: MessageSender<HandshakeOutcome>,
    pub(super) guard: TaskGuard,
}

impl IntoFuture for HandshakeTask {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let _guard = self.guard;
            let result = match timeout(self.timeout, self.incoming).await {
                Ok(Ok(connection)) => Ok(connection),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("QUIC handshake timed out".to_string()),
            };
            let _ = self.sender.send(HandshakeOutcome {
                server: self.server,
                peer: self.peer,
                result: Some(result),
            });
        })
    }
}

pub(super) struct PeerTask {
    pub(super) server: Entity,
    pub(super) peer: Entity,
    pub(super) connection: Connection,
    pub(super) send_rx: mpsc::Receiver<(Option<u64>, Bytes)>,
    pub(super) finish_rx: mpsc::Receiver<u64>,
    pub(super) clear_rx: watch::Receiver<bool>,
    pub(super) framed_streams: bool,
    pub(super) max_frame_bytes: usize,
    pub(super) frames: MessageSender<QuicFrameReceived>,
    pub(super) closed: MessageSender<PeerClosed>,
    pub(super) guard: TaskGuard,
}

impl IntoFuture for PeerTask {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let _guard = self.guard;
            if !self.framed_streams {
                let reason = self.connection.closed().await.to_string();
                let _ = self.closed.send(PeerClosed {
                    server: self.server,
                    peer: self.peer,
                    reason,
                });
                return;
            }
            let mut outbound: BTreeMap<u64, mpsc::Sender<Bytes>> = BTreeMap::new();
            let (closed_tx, mut closed_rx) = mpsc::unbounded_channel();
            let mut tasks = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = self.connection.closed() => break,
                    changed = self.clear_rx.changed() => {
                        if changed.is_err() || *self.clear_rx.borrow() {
                            break;
                        }
                    }
                    Some(id) = closed_rx.recv() => { outbound.remove(&id); }
                    Some(id) = self.finish_rx.recv() => { outbound.remove(&id); }
                    Some((target, payload)) = self.send_rx.recv() => {
                        if let Some(id) = target {
                            if let Some(tx) = outbound.get(&id)
                                && matches!(tx.try_send(payload), Err(TrySendError::Closed(_)))
                            {
                                outbound.remove(&id);
                            }
                        } else {
                            let mut sent = false;
                            while let Some((&id, tx)) = outbound.last_key_value() {
                                match tx.try_send(payload.clone()) {
                                    Ok(()) => { sent = true; break; }
                                    Err(TrySendError::Full(_)) => break,
                                    Err(TrySendError::Closed(_)) => { outbound.remove(&id); }
                                }
                            }
                            if !sent {
                                tasks.spawn(OpenBiTask {
                                    connection: self.connection.clone(),
                                    max_frame_bytes: self.max_frame_bytes,
                                    payload,
                                }.into_future());
                            }
                        }
                    }
                    accepted = self.connection.accept_bi() => {
                        let Ok((send_stream, recv_stream)) = accepted else { break };
                        let stream_id = u64::from(recv_stream.id());
                        let (out_tx, out_rx) = mpsc::channel(64);
                        outbound.insert(stream_id, out_tx);
                        tasks.spawn(StreamWriter {
                            stream_id,
                            send_stream,
                            outbound: out_rx,
                            connection: self.connection.clone(),
                            closed_stream: closed_tx.clone(),
                            max_frame_bytes: self.max_frame_bytes,
                        }.into_future());
                        tasks.spawn(StreamReader {
                            server: self.server,
                            peer: self.peer,
                            stream_id,
                            recv_stream,
                            connection: self.connection.clone(),
                            max_frame_bytes: self.max_frame_bytes,
                            frames: self.frames.clone(),
                            closed_stream: closed_tx.clone(),
                        }.into_future());
                    }
                    Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
                }
            }
            outbound.clear();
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
        })
    }
}

struct OpenBiTask {
    connection: Connection,
    max_frame_bytes: usize,
    payload: Bytes,
}

impl IntoFuture for OpenBiTask {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Ok((mut send_stream, _recv_stream)) = self.connection.open_bi().await else {
                return;
            };
            let codec = LengthPrefixed::from(self.max_frame_bytes);
            if (LengthPrefixedWrite {
                codec,
                writer: &mut send_stream,
                body: &self.payload,
            })
            .await
            .is_ok()
            {
                let _ = send_stream.finish();
            }
        })
    }
}

struct StreamWriter {
    stream_id: u64,
    send_stream: SendStream,
    outbound: mpsc::Receiver<Bytes>,
    connection: Connection,
    closed_stream: mpsc::UnboundedSender<u64>,
    max_frame_bytes: usize,
}

impl IntoFuture for StreamWriter {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let codec = LengthPrefixed::from(self.max_frame_bytes);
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
                        if (LengthPrefixedWrite {
                            codec,
                            writer: &mut self.send_stream,
                            body: &payload,
                        })
                        .await
                        .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            let _ = self.closed_stream.send(self.stream_id);
        })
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
    closed_stream: mpsc::UnboundedSender<u64>,
}

impl IntoFuture for StreamReader {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let codec = LengthPrefixed::from(self.max_frame_bytes);
            let mut delivered = false;
            loop {
                let body = match (LengthPrefixedRead {
                    codec,
                    reader: &mut self.recv_stream,
                })
                .await
                {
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
                                _ = sleep(Duration::from_millis(5)) => {}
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
            if !delivered {
                let _ = self.closed_stream.send(self.stream_id);
            }
        })
    }
}
