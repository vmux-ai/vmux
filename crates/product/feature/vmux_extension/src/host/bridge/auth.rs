use std::collections::HashMap;
use std::io::ErrorKind;

use tokio::sync::watch;
use tokio::time::{Instant, timeout, timeout_at};
use tungstenite::{Error as WsError, Message, WebSocket};

use crate::platform::BridgeStream;
use crate::protocol::{
    BRIDGE_CONTEXT_ID, BRIDGE_MAX_FRAME_SIZE, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage,
    BridgeServerMessage, ExtensionApiError, ExtensionContextKind,
};

use super::{BridgeIdentity, ExtensionBridgeServer};

pub(super) struct BridgeAuth<'a>(pub(super) &'a mut WebSocket<BridgeStream>);

impl BridgeAuth<'_> {
    pub(super) async fn authenticate(
        &mut self,
        identities: &HashMap<String, BridgeIdentity>,
        origin: &str,
        shutdown_rx: &mut watch::Receiver<bool>,
        deadline: Instant,
    ) -> Result<Option<String>, String> {
        timeout_at(deadline, async {
            while !*shutdown_rx.borrow() {
                let rejected = match self.0.read() {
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
                        self.send_frame(Some(Message::Pong(p))).await?;
                        false
                    }
                    Ok(Message::Close(_))
                    | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => return Ok(None),
                    Ok(_) => true,
                    Err(WsError::Io(e)) if e.kind() == ErrorKind::Interrupted => false,
                    Err(WsError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                        tokio::select! {
                            biased;
                            () = async { let _ = shutdown_rx.wait_for(|&s| s).await; } => return Ok(None),
                            ready = self.0.get_ref().readable() => { ready.map_err(|e| e.to_string())?; }
                        }
                        false
                    }
                    Err(error) => return Err(error.to_string()),
                };
                if rejected {
                    let err = ExtensionApiError::new("authentication_failed", "bridge authentication failed");
                    self.write_server_message(&BridgeServerMessage::Fatal(err)).await?;
                    let _ = self.send_frame(None).await;
                    return Ok(None);
                }
            }
            Ok(None)
        })
        .await
        .unwrap_or(Ok(None))
    }

    pub(super) async fn send_frame(&mut self, mut frame: Option<Message>) -> Result<(), String> {
        let mut closing = frame.is_none();
        timeout(ExtensionBridgeServer::IO_TIMEOUT, async {
            loop {
                let step = if let Some(next) = frame.take() {
                    self.0.write(next)
                } else if closing {
                    closing = false;
                    self.0.close(None)
                } else if let Err(err) = self.0.flush() {
                    Err(err)
                } else {
                    return Ok(());
                };
                let wait_write = match step {
                    Ok(()) => false,
                    Err(WsError::WriteBufferFull(unsent)) => {
                        frame = Some(*unsent);
                        let _ = self.0.flush();
                        true
                    }
                    Err(WsError::Io(e)) if e.kind() == ErrorKind::WouldBlock => true,
                    Err(WsError::Io(e)) if e.kind() == ErrorKind::Interrupted => false,
                    Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                };
                if wait_write {
                    let ready = self.0.get_ref().writable().await;
                    ready.map_err(|e| e.to_string())?;
                }
            }
        })
        .await
        .map_err(|_| "extension bridge write timed out".to_string())?
    }

    pub(super) async fn write_server_message(
        &mut self,
        msg: &BridgeServerMessage,
    ) -> Result<(), String> {
        let text = serde_json::to_string(msg).map_err(|error| error.to_string())?;
        if text.len() > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        self.send_frame(Some(Message::Text(text.into()))).await
    }
}
