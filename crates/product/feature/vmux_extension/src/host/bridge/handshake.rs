use std::collections::HashMap;

use tokio::time::{Instant, timeout_at};
use tungstenite::handshake::HandshakeError;
use tungstenite::handshake::server::{Callback, ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{WebSocket, protocol::WebSocketConfig};

use crate::platform::BridgeStream;
use crate::protocol::{BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE};

use super::{BridgeIdentity, ExtensionBridgeServer};

pub(super) struct BridgeHandshake<'a>(pub(super) &'a HashMap<String, BridgeIdentity>);

impl BridgeHandshake<'_> {
    pub(super) async fn accept_websocket(
        &self,
        stream: BridgeStream,
        deadline: Instant,
    ) -> Result<(WebSocket<BridgeStream>, String), String> {
        let config = WebSocketConfig::default()
            .read_buffer_size(ExtensionBridgeServer::READ_BUFFER_SIZE)
            .write_buffer_size(ExtensionBridgeServer::WRITE_BUFFER_SIZE)
            .max_write_buffer_size(ExtensionBridgeServer::MAX_WRITE_BUFFER_SIZE)
            .max_frame_size(Some(BRIDGE_MAX_FRAME_SIZE))
            .max_message_size(Some(BRIDGE_MAX_MESSAGE_SIZE));
        let mut origin_extension_id = None;
        let socket = timeout_at(deadline, async {
            let mut result = tungstenite::accept_hdr_with_config(
                stream,
                OriginValidator {
                    identities: self.0,
                    origin: &mut origin_extension_id,
                },
                Some(config),
            );
            loop {
                match result {
                    Ok(socket) => return Ok(socket),
                    Err(HandshakeError::Interrupted(mid)) => {
                        mid.get_ref()
                            .get_ref()
                            .ready_for_handshake()
                            .await
                            .map_err(|error| error.to_string())?;
                        result = mid.handshake();
                    }
                    Err(HandshakeError::Failure(error)) => return Err(error.to_string()),
                }
            }
        })
        .await
        .map_err(|_| "bridge handshake timed out".to_string())??;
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

struct OriginValidator<'a> {
    identities: &'a HashMap<String, BridgeIdentity>,
    origin: &'a mut Option<String>,
}

impl Callback for OriginValidator<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let Some(extension_id) = BridgeHandshake::extension_origin(request) else {
            return Err(BridgeHandshake::reject_handshake());
        };
        if !self.identities.contains_key(&extension_id) {
            return Err(BridgeHandshake::reject_handshake());
        }
        *self.origin = Some(extension_id);
        Ok(response)
    }
}
