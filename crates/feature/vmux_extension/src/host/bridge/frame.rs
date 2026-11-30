use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use polling::{Event, Events, Poller};
use tungstenite::{Message, WebSocket};

use crate::protocol::{
    BRIDGE_CONTEXT_ID, BridgeClientMessage, BridgeServerMessage, ExtensionApiError,
    ExtensionContextKind,
};

use super::{BridgeInbound, BridgeInboundQueue, ExtensionBridgeServer, QueuedServerMessage};

impl ExtensionBridgeServer {
    fn read_available_messages(
        socket: &mut WebSocket<TcpStream>,
        extension_id: &str,
        session_id: u64,
        inbound_tx: &BridgeInboundQueue,
    ) -> Result<bool, String> {
        socket
            .get_ref()
            .set_read_timeout(Some(Self::READ_DRAIN_TIMEOUT))
            .map_err(|error| error.to_string())?;
        let result = loop {
            let result = match socket.read() {
                Ok(Message::Text(text)) => match serde_json::from_str(&text) {
                    Ok(message @ BridgeClientMessage::ApiRequest(_))
                    | Ok(message @ BridgeClientMessage::Subscribe(_))
                    | Ok(message @ BridgeClientMessage::Unsubscribe { .. })
                    | Ok(message @ BridgeClientMessage::Ack { .. }) => {
                        inbound_tx.push(BridgeInbound {
                            extension_id: extension_id.into(),
                            session_id,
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
                Ok(Message::Close(_)) => break Ok(false),
                Ok(_) => Err("extension bridge received unsupported frame".into()),
                Err(tungstenite::Error::Io(error))
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    break Ok(true);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    break Ok(false);
                }
                Err(error) => Err(error.to_string()),
            };
            if let Err(error) = result {
                let _ = Self::write_server_message(
                    socket,
                    &BridgeServerMessage::Fatal(ExtensionApiError::new("protocol_error", &error)),
                );
                let _ = socket.close(None);
                break Err(error);
            }
        };
        socket
            .get_ref()
            .set_read_timeout(Some(Self::IO_TIMEOUT))
            .map_err(|error| error.to_string())?;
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
        if !ExtensionBridgeServer::read_available_messages(
            socket,
            self.extension_id,
            self.session_id,
            self.inbound_tx,
        )? {
            return Ok(());
        }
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
                        ExtensionBridgeServer::write_server_message(socket, &queued.message)?;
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
                ExtensionBridgeServer::write_server_message(
                    socket,
                    &BridgeServerMessage::Heartbeat,
                )?;
                next_heartbeat = Instant::now() + ExtensionBridgeServer::HEARTBEAT_INTERVAL;
            }
            events.clear();
            self.poller
                .wait(
                    &mut events,
                    Some(next_heartbeat.saturating_duration_since(Instant::now())),
                )
                .map_err(|error| error.to_string())?;
            if self.shutdown.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire) {
                break;
            }
            if !events
                .iter()
                .any(|event| event.key == ExtensionBridgeServer::SOCKET_EVENT_KEY && event.readable)
            {
                continue;
            }
            if !ExtensionBridgeServer::read_available_messages(
                socket,
                self.extension_id,
                self.session_id,
                self.inbound_tx,
            )? {
                return Ok(());
            }
            self.poller
                .modify(
                    socket.get_ref(),
                    Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
                )
                .map_err(|error| error.to_string())?;
        }
        let _ = socket.close(None);
        Ok(())
    }
}
