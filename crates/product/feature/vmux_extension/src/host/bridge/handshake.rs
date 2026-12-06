use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{WebSocket, protocol::WebSocketConfig};

use crate::driver::bridge::BridgeSocketDriver;
use crate::protocol::{BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE};

use super::{BridgeIdentity, ExtensionBridgeServer};

pub(super) struct BridgeHandshake<'a>(pub(super) &'a HashMap<String, BridgeIdentity>);

impl BridgeHandshake<'_> {
    #[allow(clippy::result_large_err)]
    pub(super) fn accept_websocket(
        &self,
        stream: TcpStream,
        deadline: Instant,
    ) -> Result<(WebSocket<TcpStream>, String), String> {
        struct WatchdogGuard {
            state: Arc<(Mutex<bool>, Condvar)>,
            handle: Option<std::thread::JoinHandle<()>>,
        }

        impl Drop for WatchdogGuard {
            fn drop(&mut self) {
                let (lock, cvar) = &*self.state;
                let mut completed = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                *completed = true;
                cvar.notify_all();
                drop(completed);
                if let Some(handle) = self.handle.take() {
                    let _ = handle.join();
                }
            }
        }

        let config = WebSocketConfig::default()
            .read_buffer_size(ExtensionBridgeServer::READ_BUFFER_SIZE)
            .write_buffer_size(ExtensionBridgeServer::WRITE_BUFFER_SIZE)
            .max_write_buffer_size(ExtensionBridgeServer::MAX_WRITE_BUFFER_SIZE)
            .max_frame_size(Some(BRIDGE_MAX_FRAME_SIZE))
            .max_message_size(Some(BRIDGE_MAX_MESSAGE_SIZE));
        let state = Arc::new((Mutex::new(false), Condvar::new()));
        let watchdog_state = Arc::clone(&state);
        let watchdog_stream = BridgeSocketDriver::try_clone(&stream)?;
        let handle = std::thread::Builder::new()
            .name("extension-bridge-handshake-timeout".into())
            .spawn(move || {
                let (lock, cvar) = &*watchdog_state;
                let mut completed = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                while !*completed {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        BridgeSocketDriver::shutdown(&watchdog_stream);
                        return;
                    }
                    let (guard, result) = cvar
                        .wait_timeout(completed, remaining)
                        .unwrap_or_else(|poison| poison.into_inner());
                    completed = guard;
                    if result.timed_out() && !*completed {
                        BridgeSocketDriver::shutdown(&watchdog_stream);
                        return;
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let watchdog = WatchdogGuard {
            state,
            handle: Some(handle),
        };
        let mut origin_extension_id = None;
        let socket = tungstenite::accept_hdr_with_config(
            stream,
            |request: &Request, response: Response| {
                let Some(extension_id) = Self::extension_origin(request) else {
                    return Err(Self::reject_handshake());
                };
                if !self.0.contains_key(&extension_id) {
                    return Err(Self::reject_handshake());
                }
                origin_extension_id = Some(extension_id);
                Ok(response)
            },
            Some(config),
        );
        drop(watchdog);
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
