use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::io::ErrorKind;
use std::pin::Pin;

use tokio::sync::watch;
use tokio::time::{Instant, timeout, timeout_at};
use tungstenite::{Error as WsError, Message, WebSocket};

use crate::platform::{BridgeStream, BridgeStreamReady};
use crate::protocol::{
    BRIDGE_CONTEXT_ID, BRIDGE_MAX_FRAME_SIZE, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage,
    BridgeServerMessage, ExtensionApiError, ExtensionContextKind,
};

use super::{BridgeIdentity, ExtensionBridgeServer};

pub(super) struct BridgeAuth<'a> {
    pub(super) socket: &'a mut WebSocket<BridgeStream>,
    pub(super) identities: &'a HashMap<String, BridgeIdentity>,
    pub(super) origin: &'a str,
    pub(super) shutdown_rx: &'a mut watch::Receiver<bool>,
    pub(super) deadline: Instant,
}

impl<'a> IntoFuture for BridgeAuth<'a> {
    type Output = Result<Option<String>, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            socket,
            identities,
            origin,
            shutdown_rx,
            deadline,
        } = self;
        Box::pin(async move {
            timeout_at(deadline, async {
                while !*shutdown_rx.borrow() {
                    let rejected = match socket.read() {
                        Ok(Message::Text(text)) => {
                            if let Ok(BridgeClientMessage::Hello(h)) = serde_json::from_str(&text)
                                && let Some(id) = identities.get(&h.extension_id)
                                && (h.protocol_version, h.extension_id.as_str(), &h.profile_id)
                                    == (BRIDGE_PROTOCOL_VERSION, origin, &id.profile_id)
                                && h.token == id.token
                                && h.context_id == BRIDGE_CONTEXT_ID
                                && h.context_kind == ExtensionContextKind::BridgePage
                            {
                                return Ok(Some(h.extension_id));
                            }
                            true
                        }
                        Ok(Message::Ping(p)) => {
                            BridgeFrameWrite {
                                socket: &mut *socket,
                                frame: Some(Message::Pong(p)),
                            }
                            .await?;
                            false
                        }
                        Ok(Message::Close(_))
                        | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                            return Ok(None);
                        }
                        Ok(_) => true,
                        Err(WsError::Io(e)) if e.kind() == ErrorKind::Interrupted => false,
                        Err(WsError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                            tokio::select! {
                                biased;
                                () = async { let _ = shutdown_rx.wait_for(|&s| s).await; } => return Ok(None),
                                ready = BridgeStreamReady(socket.get_ref(), Some(false)) => { ready.map_err(|e| e.to_string())?; }
                            }
                            false
                        }
                        Err(error) => return Err(error.to_string()),
                    };
                    if rejected {
                        let err = ExtensionApiError::from((
                            "authentication_failed",
                            "bridge authentication failed",
                        ));
                        BridgeFrameWrite::try_from((
                            &mut *socket,
                            &BridgeServerMessage::Fatal(err),
                        ))?
                        .await?;
                        let _ = BridgeFrameWrite {
                            socket,
                            frame: None,
                        }
                        .await;
                        return Ok(None);
                    }
                }
                Ok(None)
            })
            .await
            .unwrap_or(Ok(None))
        })
    }
}

pub(super) struct BridgeFrameWrite<'a> {
    pub(super) socket: &'a mut WebSocket<BridgeStream>,
    pub(super) frame: Option<Message>,
}

impl<'a> TryFrom<(&'a mut WebSocket<BridgeStream>, &BridgeServerMessage)> for BridgeFrameWrite<'a> {
    type Error = String;

    fn try_from(
        (socket, msg): (&'a mut WebSocket<BridgeStream>, &BridgeServerMessage),
    ) -> Result<Self, Self::Error> {
        let text = serde_json::to_string(msg).map_err(|error| error.to_string())?;
        if text.len() > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        Ok(Self {
            socket,
            frame: Some(Message::Text(text.into())),
        })
    }
}

impl<'a> IntoFuture for BridgeFrameWrite<'a> {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self { socket, mut frame } = self;
        Box::pin(async move {
            let mut closing = frame.is_none();
            timeout(ExtensionBridgeServer::IO_TIMEOUT, async {
                loop {
                    let step = if let Some(next) = frame.take() {
                        socket.write(next)
                    } else if closing {
                        closing = false;
                        socket.close(None)
                    } else if let Err(err) = socket.flush() {
                        Err(err)
                    } else {
                        return Ok(());
                    };
                    let wait_write = match step {
                        Ok(()) => false,
                        Err(WsError::WriteBufferFull(unsent)) => {
                            frame = Some(*unsent);
                            let _ = socket.flush();
                            true
                        }
                        Err(WsError::Io(e)) if e.kind() == ErrorKind::WouldBlock => true,
                        Err(WsError::Io(e)) if e.kind() == ErrorKind::Interrupted => false,
                        Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => return Ok(()),
                        Err(error) => return Err(error.to_string()),
                    };
                    if wait_write {
                        let ready = BridgeStreamReady(socket.get_ref(), Some(true)).await;
                        ready.map_err(|e| e.to_string())?;
                    }
                }
            })
            .await
            .map_err(|_| "extension bridge write timed out".to_string())?
        })
    }
}
