use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{WebSocket, protocol::WebSocketConfig};

use crate::driver::bridge::BridgeSocketDriver;
use crate::protocol::{BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE};

use super::{BridgeIdentity, ExtensionBridgeServer};

impl ExtensionBridgeServer {
    #[allow(clippy::result_large_err)]
    pub(super) fn accept_websocket(
        stream: TcpStream,
        identities: &HashMap<String, BridgeIdentity>,
        deadline: Instant,
    ) -> Result<(WebSocket<TcpStream>, String), String> {
        let config = WebSocketConfig::default()
            .read_buffer_size(Self::READ_BUFFER_SIZE)
            .write_buffer_size(Self::WRITE_BUFFER_SIZE)
            .max_write_buffer_size(Self::MAX_WRITE_BUFFER_SIZE)
            .max_frame_size(Some(BRIDGE_MAX_FRAME_SIZE))
            .max_message_size(Some(BRIDGE_MAX_MESSAGE_SIZE));
        let completed = Arc::new(AtomicBool::new(false));
        let watchdog_completed = Arc::clone(&completed);
        let watchdog_stream = BridgeSocketDriver::try_clone(&stream)?;
        std::thread::Builder::new()
            .name("extension-bridge-handshake-timeout".into())
            .spawn(move || {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                if !watchdog_completed.load(Ordering::Acquire) {
                    BridgeSocketDriver::shutdown(&watchdog_stream);
                }
            })
            .map_err(|error| error.to_string())?;
        let mut origin_extension_id = None;
        let socket = tungstenite::accept_hdr_with_config(
            stream,
            |request: &Request, response: Response| {
                let Some(extension_id) = Self::extension_origin(request) else {
                    return Err(Self::reject_handshake());
                };
                if !identities.contains_key(&extension_id) {
                    return Err(Self::reject_handshake());
                }
                origin_extension_id = Some(extension_id);
                Ok(response)
            },
            Some(config),
        );
        completed.store(true, Ordering::Release);
        let socket = socket.map_err(|error| error.to_string())?;
        origin_extension_id
            .map(|origin| (socket, origin))
            .ok_or_else(|| "bridge handshake did not record an extension origin".into())
    }

    fn extension_origin(request: &Request) -> Option<String> {
        let origin = request.headers().get("origin")?.to_str().ok()?;
        let extension_id = origin
            .strip_prefix("chrome-extension://")?
            .trim_end_matches('/');
        (extension_id.len() == 32 && extension_id.bytes().all(|byte| matches!(byte, b'a'..=b'p')))
            .then(|| extension_id.to_string())
    }

    fn reject_handshake() -> ErrorResponse {
        let mut response = ErrorResponse::new(Some("forbidden bridge origin".into()));
        *response.status_mut() = StatusCode::FORBIDDEN;
        response
    }
}
