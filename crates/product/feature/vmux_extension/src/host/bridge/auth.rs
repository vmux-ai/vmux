use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tungstenite::{Message, WebSocket};

use crate::protocol::{
    BRIDGE_CONTEXT_ID, BRIDGE_MAX_FRAME_SIZE, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage,
    BridgeServerMessage, ExtensionApiError, ExtensionContextKind,
};

use super::BridgeIdentity;
use super::socket::BridgeStream;

pub(super) struct BridgeAuth<'a>(pub(super) &'a mut WebSocket<TcpStream>);

impl BridgeAuth<'_> {
    pub(super) fn authenticate(
        &mut self,
        identities: &HashMap<String, BridgeIdentity>,
        origin_extension_id: &str,
        shutdown: &AtomicBool,
        deadline: Instant,
    ) -> Result<Option<String>, String> {
        loop {
            let now = Instant::now();
            if shutdown.load(Ordering::Acquire) || now >= deadline {
                return Ok(None);
            }
            self.0
                .get_ref()
                .set_bridge_read_timeout(Some(deadline - now))?;
            match self.0.read() {
                Ok(Message::Text(text)) => {
                    let Ok(BridgeClientMessage::Hello(hello)) = serde_json::from_str(&text) else {
                        self.reject_authentication()?;
                        return Ok(None);
                    };
                    let authenticated =
                        identities.get(&hello.extension_id).is_some_and(|identity| {
                            hello.protocol_version == BRIDGE_PROTOCOL_VERSION
                                && hello.extension_id == origin_extension_id
                                && hello.extension_id == identity.extension_id
                                && hello.profile_id == identity.profile_id
                                && hello.token == identity.token
                                && hello.context_id == BRIDGE_CONTEXT_ID
                                && hello.context_kind == ExtensionContextKind::BridgePage
                        });
                    if !authenticated {
                        self.reject_authentication()?;
                        return Ok(None);
                    }
                    return Ok(Some(hello.extension_id));
                }
                Ok(Message::Ping(payload)) => self
                    .0
                    .send(Message::Pong(payload))
                    .map_err(|error| error.to_string())?,
                Ok(Message::Close(_)) => return Ok(None),
                Ok(_) => {
                    self.reject_authentication()?;
                    return Ok(None);
                }
                Err(tungstenite::Error::Io(error))
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Ok(None);
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    fn reject_authentication(&mut self) -> Result<(), String> {
        self.write_server_message(&BridgeServerMessage::Fatal(ExtensionApiError::new(
            "authentication_failed",
            "bridge authentication failed",
        )))?;
        self.0.close(None).map_err(|error| error.to_string())
    }

    pub(super) fn write_server_message(
        &mut self,
        message: &BridgeServerMessage,
    ) -> Result<(), String> {
        let text = serde_json::to_string(message).map_err(|error| error.to_string())?;
        if text.len() > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        self.0
            .send(Message::Text(text.into()))
            .map_err(|error| error.to_string())
    }
}
