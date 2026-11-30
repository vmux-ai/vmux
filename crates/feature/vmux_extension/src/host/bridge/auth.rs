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

use super::{BridgeIdentity, ExtensionBridgeServer};

impl ExtensionBridgeServer {
    pub(super) fn authenticate(
        socket: &mut WebSocket<TcpStream>,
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
            socket
                .get_ref()
                .set_read_timeout(Some(deadline - now))
                .map_err(|error| error.to_string())?;
            match socket.read() {
                Ok(Message::Text(text)) => {
                    let Ok(BridgeClientMessage::Hello(hello)) = serde_json::from_str(&text) else {
                        Self::reject_authentication(socket)?;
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
                        Self::reject_authentication(socket)?;
                        return Ok(None);
                    }
                    return Ok(Some(hello.extension_id));
                }
                Ok(Message::Ping(payload)) => socket
                    .send(Message::Pong(payload))
                    .map_err(|error| error.to_string())?,
                Ok(Message::Close(_)) => return Ok(None),
                Ok(_) => {
                    Self::reject_authentication(socket)?;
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

    fn reject_authentication(socket: &mut WebSocket<TcpStream>) -> Result<(), String> {
        Self::write_server_message(
            socket,
            &BridgeServerMessage::Fatal(ExtensionApiError::new(
                "authentication_failed",
                "bridge authentication failed",
            )),
        )?;
        socket.close(None).map_err(|error| error.to_string())
    }

    pub(super) fn write_server_message(
        socket: &mut WebSocket<TcpStream>,
        message: &BridgeServerMessage,
    ) -> Result<(), String> {
        let text = serde_json::to_string(message).map_err(|error| error.to_string())?;
        if text.len() > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        socket
            .send(Message::Text(text.into()))
            .map_err(|error| error.to_string())
    }
}
