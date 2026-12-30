use std::future::{Future, IntoFuture};
use std::io::ErrorKind;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{mpsc, watch};
use tokio::task::yield_now;
use tokio::time::{Instant, sleep_until};
use tungstenite::{Error as WsError, Message, WebSocket};

use crate::platform::{BridgeStream, BridgeStreamReady};
use crate::protocol::{
    BRIDGE_CONTEXT_ID, BridgeClientMessage, BridgeServerMessage, ExtensionApiError,
    ExtensionContextKind,
};

use super::auth::BridgeFrameWrite;
use super::{BridgeInbound, BridgeInboundQueue, ExtensionBridgeServer, QueuedServerMessage};

enum ReadDrain {
    Closed,
    Idle,
    More,
}

struct InboundReader<'a> {
    extension_id: &'a str,
    session_id: u64,
    inbound_tx: &'a BridgeInboundQueue,
    shutdown_rx: &'a watch::Receiver<bool>,
    cancel_rx: &'a watch::Receiver<bool>,
    socket: &'a mut WebSocket<BridgeStream>,
}

impl InboundReader<'_> {
    const MAX_FRAMES_PER_POLL: usize = 64;
}

impl<'a> IntoFuture for InboundReader<'a> {
    type Output = Result<ReadDrain, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            extension_id,
            session_id,
            inbound_tx,
            shutdown_rx,
            cancel_rx,
            socket,
        } = self;
        Box::pin(async move {
            let mut frames = 0usize;
            loop {
                if *shutdown_rx.borrow() || *cancel_rx.borrow() {
                    return Ok(ReadDrain::Closed);
                }
                if frames >= Self::MAX_FRAMES_PER_POLL {
                    return Ok(ReadDrain::More);
                }
                let result = match socket.read() {
                    Ok(Message::Text(text)) => match serde_json::from_str(&text) {
                        Ok(message @ BridgeClientMessage::ApiRequest(_))
                        | Ok(message @ BridgeClientMessage::Subscribe(_))
                        | Ok(message @ BridgeClientMessage::Unsubscribe { .. })
                        | Ok(message @ BridgeClientMessage::Ack { .. }) => {
                            inbound_tx
                                .sender
                                .send(BridgeInbound {
                                    extension_id: extension_id.into(),
                                    session_id,
                                    context_id: BRIDGE_CONTEXT_ID.into(),
                                    context_kind: ExtensionContextKind::BridgePage,
                                    message,
                                })
                                .map_err(|error| {
                                    format!("extension bridge inbound queue failed: {error}")
                                })?;
                            Ok(())
                        }
                        Ok(BridgeClientMessage::Hello(_)) => {
                            Err("extension bridge received duplicate hello".into())
                        }
                        Err(error) => Err(format!(
                            "extension bridge received malformed frame: {error}"
                        )),
                    },
                    Ok(Message::Ping(payload)) => {
                        BridgeFrameWrite {
                            socket: &mut *socket,
                            frame: Some(Message::Pong(payload)),
                        }
                        .await
                    }
                    Ok(Message::Pong(_)) => Ok(()),
                    Ok(Message::Close(_)) => return Ok(ReadDrain::Closed),
                    Ok(_) => Err("extension bridge received unsupported frame".into()),
                    Err(WsError::Io(error)) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                        return Ok(ReadDrain::Idle);
                    }
                    Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                        return Ok(ReadDrain::Closed);
                    }
                    Err(error) => Err(error.to_string()),
                };
                if let Err(error) = result {
                    let fatal = BridgeServerMessage::Fatal(ExtensionApiError::from((
                        "protocol_error",
                        &error,
                    )));
                    if let Ok(write) = BridgeFrameWrite::try_from((&mut *socket, &fatal)) {
                        let _ = write.await;
                    }
                    let _ = BridgeFrameWrite {
                        socket: &mut *socket,
                        frame: None,
                    }
                    .await;
                    return Err(error);
                }
                frames += 1;
            }
        })
    }
}

pub(super) struct ConnectionRoute<'a> {
    pub(super) extension_id: &'a str,
    pub(super) session_id: u64,
    pub(super) inbound_tx: &'a BridgeInboundQueue,
    pub(super) outbound_rx: mpsc::Receiver<QueuedServerMessage>,
    pub(super) queued_bytes: &'a AtomicUsize,
    pub(super) shutdown_rx: watch::Receiver<bool>,
    pub(super) cancel_rx: watch::Receiver<bool>,
    pub(super) socket: &'a mut WebSocket<BridgeStream>,
}

impl<'a> IntoFuture for ConnectionRoute<'a> {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            extension_id,
            session_id,
            inbound_tx,
            mut outbound_rx,
            queued_bytes,
            mut shutdown_rx,
            mut cancel_rx,
            socket,
        } = self;
        Box::pin(async move {
            let mut next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
            let mut should_read = true;
            let mut queued_outbound = None;
            while !*shutdown_rx.borrow() && !*cancel_rx.borrow() {
                if should_read {
                    let drain = InboundReader {
                        extension_id,
                        session_id,
                        inbound_tx,
                        shutdown_rx: &shutdown_rx,
                        cancel_rx: &cancel_rx,
                        socket: &mut *socket,
                    }
                    .await?;
                    should_read = match drain {
                        ReadDrain::Closed => return Ok(()),
                        ReadDrain::Idle => false,
                        ReadDrain::More => true,
                    };
                }
                loop {
                    let next = match queued_outbound.take() {
                        Some(queued) => queued,
                        None => match outbound_rx.try_recv() {
                            Ok(queued) => queued,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return Ok(()),
                        },
                    };
                    queued_bytes.fetch_sub(next.bytes, Ordering::AcqRel);
                    let fatal = matches!(next.message, BridgeServerMessage::Fatal(_));
                    BridgeFrameWrite::try_from((&mut *socket, &next.message))?.await?;
                    if fatal {
                        let _ = BridgeFrameWrite {
                            socket: &mut *socket,
                            frame: None,
                        }
                        .await;
                        return Ok(());
                    }
                }
                if Instant::now() >= next_heartbeat {
                    BridgeFrameWrite::try_from((&mut *socket, &BridgeServerMessage::Heartbeat))?
                        .await?;
                    next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
                }
                if should_read {
                    yield_now().await;
                    continue;
                }
                tokio::select! {
                    biased;
                    () = async { let _ = shutdown_rx.wait_for(|&stopped| stopped).await; } => break,
                    () = async { let _ = cancel_rx.wait_for(|&stopped| stopped).await; } => break,
                    outbound = outbound_rx.recv() => {
                        let Some(queued) = outbound else {
                            return Ok(());
                        };
                        queued_outbound = Some(queued);
                    }
                    () = sleep_until(next_heartbeat) => {}
                    ready = BridgeStreamReady(socket.get_ref(), Some(false)) => {
                        ready.map_err(|error| error.to_string())?;
                        should_read = true;
                    }
                }
            }
            let _ = BridgeFrameWrite {
                socket,
                frame: None,
            }
            .await;
            Ok(())
        })
    }
}
