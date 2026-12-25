use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use polling::{Event, Events, Poller};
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
    shutdown: &'a AtomicBool,
    cancelled: &'a AtomicBool,
}

impl InboundReader<'_> {
    const MAX_FRAMES_PER_POLL: usize = 64;

    fn read_available_messages(
        &self,
        socket: &mut WebSocket<TcpStream>,
    ) -> Result<ReadDrain, String> {
        BridgeStream(socket.get_ref())
            .set_bridge_read_timeout(Some(ExtensionBridgeServer::READ_DRAIN_TIMEOUT))?;
        let mut frames = 0usize;
        let result = loop {
            if self.shutdown.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire) {
                break Ok(ReadDrain::Closed);
            }
            if frames >= Self::MAX_FRAMES_PER_POLL {
                break Ok(ReadDrain::More);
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
                Ok(Message::Ping(payload)) => socket
                    .send(Message::Pong(payload))
                    .map_err(|error| error.to_string()),
                Ok(Message::Pong(_)) => Ok(()),
                Ok(Message::Close(_)) => break Ok(ReadDrain::Closed),
                Ok(_) => Err("extension bridge received unsupported frame".into()),
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::Interrupted => {
                    continue;
                }
                Err(tungstenite::Error::Io(error))
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    break Ok(ReadDrain::Idle);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    break Ok(ReadDrain::Closed);
                }
                Err(error) => Err(error.to_string()),
            };
            if let Err(error) = result {
                let _ = BridgeAuth(socket).write_server_message(&BridgeServerMessage::Fatal(
                    ExtensionApiError::new("protocol_error", &error),
                ));
                let _ = socket.close(None);
                break Err(error);
            }
            frames += 1;
        };
        BridgeStream(socket.get_ref())
            .set_bridge_read_timeout(Some(ExtensionBridgeServer::IO_TIMEOUT))?;
        result
    }
}

pub(super) struct ConnectionRoute<'a> {
    pub(super) extension_id: &'a str,
    pub(super) session_id: u64,
    pub(super) inbound_tx: &'a BridgeInboundQueue,
    pub(super) outbound_rx: &'a crossbeam_channel::Receiver<QueuedServerMessage>,
    pub(super) queued_bytes: &'a AtomicUsize,
    pub(super) shutdown: &'a AtomicBool,
    pub(super) cancelled: &'a AtomicBool,
    pub(super) poller: &'a Poller,
}

impl ConnectionRoute<'_> {
    pub(super) fn run(&self, socket: &mut WebSocket<TcpStream>) -> Result<(), String> {
        let mut next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
        let mut events = Events::new();
        let reader = InboundReader {
            extension_id: self.extension_id,
            session_id: self.session_id,
            inbound_tx: self.inbound_tx,
            shutdown: self.shutdown,
            cancelled: self.cancelled,
        };
        let mut pending_inbound = match reader.read_available_messages(socket)? {
            ReadDrain::Closed => return Ok(()),
            ReadDrain::Idle => false,
            ReadDrain::More => true,
        };
        self.poller
            .modify(
                socket.get_ref(),
                Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
            )
            .map_err(|error| error.to_string())?;
        while !self.shutdown.load(Ordering::Acquire) && !self.cancelled.load(Ordering::Acquire) {
            loop {
                match self.outbound_rx.try_recv() {
                    Ok(queued) => {
                        self.queued_bytes.fetch_sub(queued.bytes, Ordering::AcqRel);
                        let fatal = matches!(queued.message, BridgeServerMessage::Fatal(_));
                        BridgeAuth(socket).write_server_message(&queued.message)?;
                        if fatal {
                            let _ = socket.close(None);
                            return Ok(());
                        }
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => return Ok(()),
                }
            }
            if Instant::now() >= next_heartbeat {
                BridgeAuth(socket).write_server_message(&BridgeServerMessage::Heartbeat)?;
                next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
            }
            events.clear();
            let timeout = if pending_inbound {
                Duration::ZERO
            } else {
                next_heartbeat.saturating_duration_since(Instant::now())
            };
            if let Err(error) = self.poller.wait(&mut events, Some(timeout)) {
                if error.kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err(error.to_string());
            }
            if self.shutdown.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire) {
                break;
            }
            let readable = events.iter().any(|event| {
                event.key == ExtensionBridgeServer::SOCKET_EVENT_KEY && event.readable
            });
            if !readable && !pending_inbound {
                continue;
            }
            pending_inbound = match reader.read_available_messages(socket)? {
                ReadDrain::Closed => return Ok(()),
                ReadDrain::Idle => false,
                ReadDrain::More => true,
            };
            if readable {
                self.poller
                    .modify(
                        socket.get_ref(),
                        Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
        let _ = socket.close(None);
        Ok(())
    }
}
