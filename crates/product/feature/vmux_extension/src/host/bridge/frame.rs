use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{mpsc, watch};
use tokio::task::yield_now;
use tokio::time::{Instant, sleep_until};
use tungstenite::{Message, WebSocket};

use crate::platform::BridgeStream;
use crate::protocol::{
    BRIDGE_CONTEXT_ID, BridgeClientMessage, BridgeServerMessage, ExtensionApiError,
    ExtensionContextKind,
};

use super::auth::BridgeAuth;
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
}

impl InboundReader<'_> {
    const MAX_FRAMES_PER_POLL: usize = 64;

    async fn read_available_messages(
        &self,
        socket: &mut WebSocket<BridgeStream>,
    ) -> Result<ReadDrain, String> {
        let mut frames = 0usize;
        loop {
            if *self.shutdown_rx.borrow() || *self.cancel_rx.borrow() {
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
                        self.inbound_tx.push(BridgeInbound {
                            extension_id: self.extension_id.into(),
                            session_id: self.session_id,
                            context_id: BRIDGE_CONTEXT_ID.into(),
                            context_kind: ExtensionContextKind::BridgePage,
                            message,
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
                    BridgeAuth(socket)
                        .send_frame(Some(Message::Pong(payload)))
                        .await
                }
                Ok(Message::Pong(_)) => Ok(()),
                Ok(Message::Close(_)) => return Ok(ReadDrain::Closed),
                Ok(_) => Err("extension bridge received unsupported frame".into()),
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::Interrupted => {
                    continue;
                }
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                    return Ok(ReadDrain::Idle);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Ok(ReadDrain::Closed);
                }
                Err(error) => Err(error.to_string()),
            };
            if let Err(error) = result {
                let _ = BridgeAuth(socket)
                    .write_server_message(&BridgeServerMessage::Fatal(ExtensionApiError::new(
                        "protocol_error",
                        &error,
                    )))
                    .await;
                let _ = BridgeAuth(socket).send_frame(None).await;
                return Err(error);
            }
            frames += 1;
        }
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
}

impl ConnectionRoute<'_> {
    pub(super) async fn run(&mut self, socket: &mut WebSocket<BridgeStream>) -> Result<(), String> {
        let mut next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
        let mut should_read = true;
        let mut queued_outbound = None;
        while !*self.shutdown_rx.borrow() && !*self.cancel_rx.borrow() {
            if should_read {
                let reader = InboundReader {
                    extension_id: self.extension_id,
                    session_id: self.session_id,
                    inbound_tx: self.inbound_tx,
                    shutdown_rx: &self.shutdown_rx,
                    cancel_rx: &self.cancel_rx,
                };
                should_read = match reader.read_available_messages(socket).await? {
                    ReadDrain::Closed => return Ok(()),
                    ReadDrain::Idle => false,
                    ReadDrain::More => true,
                };
            }
            loop {
                let next = match queued_outbound.take() {
                    Some(queued) => queued,
                    None => match self.outbound_rx.try_recv() {
                        Ok(queued) => queued,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return Ok(()),
                    },
                };
                self.queued_bytes.fetch_sub(next.bytes, Ordering::AcqRel);
                let fatal = matches!(next.message, BridgeServerMessage::Fatal(_));
                BridgeAuth(socket)
                    .write_server_message(&next.message)
                    .await?;
                if fatal {
                    let _ = BridgeAuth(socket).send_frame(None).await;
                    return Ok(());
                }
            }
            if Instant::now() >= next_heartbeat {
                BridgeAuth(socket)
                    .write_server_message(&BridgeServerMessage::Heartbeat)
                    .await?;
                next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
            }
            if should_read {
                yield_now().await;
                continue;
            }
            tokio::select! {
                biased;
                () = async { let _ = self.shutdown_rx.wait_for(|&stopped| stopped).await; } => break,
                () = async { let _ = self.cancel_rx.wait_for(|&stopped| stopped).await; } => break,
                outbound = self.outbound_rx.recv() => {
                    let Some(queued) = outbound else {
                        return Ok(());
                    };
                    queued_outbound = Some(queued);
                }
                () = sleep_until(next_heartbeat) => {}
                ready = socket.get_ref().readable() => {
                    ready.map_err(|error| error.to_string())?;
                    should_read = true;
                }
            }
        }
        let _ = BridgeAuth(socket).send_frame(None).await;
        Ok(())
    }
}
