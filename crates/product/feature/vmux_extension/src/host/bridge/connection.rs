use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use polling::{Event, Events, Poller};

use crate::driver::bridge::BridgeSocketDriver;
use crate::protocol::{BRIDGE_PROTOCOL_VERSION, BridgeServerMessage};

use super::auth::BridgeAuth;
use super::frame::ConnectionRoute;
use super::handshake::BridgeHandshake;
use super::{BridgeIdentity, BridgeInboundQueue, BridgeSession, ExtensionBridgeServer};

pub(super) struct BridgeAcceptLoop {
    pub(super) identities: HashMap<String, BridgeIdentity>,
    pub(super) inbound_tx: BridgeInboundQueue,
    pub(super) sessions: Arc<Mutex<HashMap<String, BridgeSession>>>,
    pub(super) shutdown: Arc<AtomicBool>,
    pub(super) active_connections: Arc<AtomicUsize>,
    pub(super) unauthenticated_connections: Arc<AtomicUsize>,
    pub(super) poller: Arc<Poller>,
    pub(super) next_session_id: Arc<AtomicU64>,
}

struct BridgeConnection<'a>(&'a HashMap<String, BridgeIdentity>);

impl BridgeConnection<'_> {
    fn handle(
        &self,
        stream: TcpStream,
        inbound_tx: &BridgeInboundQueue,
        sessions: &Arc<Mutex<HashMap<String, BridgeSession>>>,
        shutdown: &Arc<AtomicBool>,
        unauthenticated_permit: CounterGuard,
        session_id: u64,
    ) -> Result<(), String> {
        let authentication_deadline =
            Instant::now() + ExtensionBridgeServer::AUTHENTICATION_TIMEOUT;
        BridgeSocketDriver::configure_blocking(
            &stream,
            ExtensionBridgeServer::AUTHENTICATION_TIMEOUT,
            ExtensionBridgeServer::IO_TIMEOUT,
        )?;
        let (mut socket, origin_extension_id) =
            BridgeHandshake(self.0).accept_websocket(stream, authentication_deadline)?;
        let Some(extension_id) = BridgeAuth(&mut socket).authenticate(
            self.0,
            &origin_extension_id,
            shutdown,
            authentication_deadline,
        )?
        else {
            return Ok(());
        };
        drop(unauthenticated_permit);
        BridgeSocketDriver::set_read_timeout(
            socket.get_ref(),
            Some(ExtensionBridgeServer::IO_TIMEOUT),
        )?;
        bevy::log::info!("extension bridge authenticated");
        let poller = Arc::new(Poller::new().map_err(|error| error.to_string())?);
        unsafe {
            poller
                .add(
                    socket.get_ref(),
                    Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
                )
                .map_err(|error| error.to_string())?;
        }
        let (outbound_tx, outbound_rx) =
            crossbeam_channel::bounded(ExtensionBridgeServer::MAX_OUTBOUND_MESSAGES);
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let session = BridgeSession {
            session_id,
            outbound_tx: outbound_tx.clone(),
            queued_bytes: Arc::clone(&queued_bytes),
            poller: Arc::clone(&poller),
            cancelled: Arc::clone(&cancelled),
        };
        let previous = sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(extension_id.clone(), session);
        if let Some(previous) = previous {
            previous.cancelled.store(true, Ordering::Release);
            let _ = previous.poller.notify();
        }

        let result = BridgeAuth(&mut socket)
            .write_server_message(&BridgeServerMessage::Ready {
                protocol_version: BRIDGE_PROTOCOL_VERSION,
            })
            .and_then(|()| {
                ConnectionRoute {
                    extension_id: &extension_id,
                    session_id,
                    inbound_tx,
                    outbound_rx: &outbound_rx,
                    queued_bytes: &queued_bytes,
                    shutdown,
                    cancelled: &cancelled,
                    poller: &poller,
                }
                .run(&mut socket)
            });
        let mut sessions = sessions.lock().unwrap_or_else(|error| error.into_inner());
        if sessions
            .get(&extension_id)
            .is_some_and(|session| session.session_id == session_id)
        {
            sessions.remove(&extension_id);
        }
        drop(sessions);
        let _ = poller.delete(socket.get_ref());
        result
    }
}

impl BridgeAcceptLoop {
    pub(super) fn run(self, listener: TcpListener) {
        let Self {
            identities,
            inbound_tx,
            sessions,
            shutdown,
            active_connections,
            unauthenticated_connections,
            poller,
            next_session_id,
        } = self;
        let mut events = Events::new();
        while !shutdown.load(Ordering::Acquire) {
            events.clear();
            if let Err(error) = poller.wait(&mut events, None) {
                if error.kind() == ErrorKind::Interrupted {
                    continue;
                }
                bevy::log::warn!("extension bridge accept poll failed: {error}");
                break;
            }
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            loop {
                match BridgeSocketDriver::accept(&listener) {
                    Ok((stream, _)) => {
                        let Some(active_permit) = CounterGuard::try_acquire(
                            &active_connections,
                            ExtensionBridgeServer::MAX_CONNECTIONS,
                        ) else {
                            continue;
                        };
                        let Some(unauthenticated_permit) = CounterGuard::try_acquire(
                            &unauthenticated_connections,
                            ExtensionBridgeServer::MAX_UNAUTHENTICATED_CONNECTIONS,
                        ) else {
                            drop(active_permit);
                            continue;
                        };
                        let identities = identities.clone();
                        let inbound_tx = inbound_tx.clone();
                        let sessions = Arc::clone(&sessions);
                        let shutdown = Arc::clone(&shutdown);
                        let session_id = next_session_id.fetch_add(1, Ordering::AcqRel).max(1);
                        if let Err(error) = std::thread::Builder::new()
                            .name("extension-bridge-connection".into())
                            .spawn(move || {
                                let _active_permit = active_permit;
                                if let Err(error) = BridgeConnection(&identities).handle(
                                    stream,
                                    &inbound_tx,
                                    &sessions,
                                    &shutdown,
                                    unauthenticated_permit,
                                    session_id,
                                ) {
                                    bevy::log::warn!("extension bridge connection failed: {error}");
                                }
                            })
                        {
                            bevy::log::warn!(
                                "failed to spawn extension bridge connection: {error}"
                            );
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => {
                        bevy::log::warn!("extension bridge accept failed: {error}");
                        break;
                    }
                }
            }
            if let Err(error) = poller.modify(
                &listener,
                Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
            ) {
                bevy::log::warn!("extension bridge accept rearm failed: {error}");
                break;
            }
        }
        let _ = poller.delete(&listener);
    }
}

pub(super) struct CounterGuard {
    pub(super) counter: Arc<AtomicUsize>,
}

impl CounterGuard {
    pub(super) fn try_acquire(counter: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
        counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |c| {
                (c < limit).then_some(c + 1)
            })
            .ok()?;
        Some(Self {
            counter: Arc::clone(counter),
        })
    }
}

impl Drop for CounterGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}
