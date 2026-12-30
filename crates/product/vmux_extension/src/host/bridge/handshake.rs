use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::pin::Pin;

use tokio::time::{Instant, timeout_at};
use tungstenite::handshake::HandshakeError;
use tungstenite::handshake::server::{Callback, ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{WebSocket, protocol::WebSocketConfig};

use crate::platform::{BridgeStream, BridgeStreamReady};
use crate::protocol::{BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE};

use super::{BridgeIdentity, ExtensionBridgeServer};

pub(super) struct BridgeHandshake<'a> {
    pub(super) identities: &'a HashMap<String, BridgeIdentity>,
    pub(super) stream: BridgeStream,
    pub(super) deadline: Instant,
}

impl<'a> IntoFuture for BridgeHandshake<'a> {
    type Output = Result<(WebSocket<BridgeStream>, String), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            identities,
            stream,
            deadline,
        } = self;
        Box::pin(async move {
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
                        identities,
                        origin: &mut origin_extension_id,
                    },
                    Some(config),
                );
                loop {
                    match result {
                        Ok(socket) => return Ok(socket),
                        Err(HandshakeError::Interrupted(mid)) => {
                            BridgeStreamReady(mid.get_ref().get_ref(), None)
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
        })
    }
}

struct OriginValidator<'a> {
    identities: &'a HashMap<String, BridgeIdentity>,
    origin: &'a mut Option<String>,
}

impl Callback for OriginValidator<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let reject = || {
            let mut forbidden = ErrorResponse::new(Some("forbidden bridge origin".into()));
            *forbidden.status_mut() = StatusCode::FORBIDDEN;
            forbidden
        };
        let extension_id = request
            .headers()
            .get("origin")
            .and_then(|value| value.to_str().ok())
            .and_then(|origin| origin.strip_prefix("chrome-extension://"))
            .map(|origin| origin.trim_end_matches('/'))
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'a'..=b'p')));
        let Some(extension_id) = extension_id else {
            return Err(reject());
        };
        if !self.identities.contains_key(extension_id) {
            return Err(reject());
        }
        *self.origin = Some(extension_id.to_string());
        Ok(response)
    }
}
