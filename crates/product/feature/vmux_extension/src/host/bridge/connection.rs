use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::platform::{BridgeListener, BridgeStream};
use crate::protocol::{BRIDGE_PROTOCOL_VERSION, BridgeServerMessage};

use super::auth::BridgeAuth;
use super::frame::ConnectionRoute;
use super::handshake::BridgeHandshake;
use super::{BridgeIdentity, BridgeInboundQueue, BridgeSession, ExtensionBridgeServer};

pub(super) struct BridgeAcceptLoop {
    pub(super) identities: HashMap<String, BridgeIdentity>,
    pub(super) inbound_tx: BridgeInboundQueue,
    pub(super) sessions: Arc<Mutex<HashMap<String, BridgeSession>>>,
    pub(super) shutdown_rx: watch::Receiver<bool>,
    pub(super) active_connections: Arc<AtomicUsize>,
    pub(super) unauthenticated_connections: Arc<AtomicUsize>,
    pub(super) next_session_id: Arc<AtomicU64>,
}

struct BridgeConnection<'a>(&'a HashMap<String, BridgeIdentity>);

impl BridgeConnection<'_> {
    async fn handle(
        &self,
        stream: BridgeStream,
        inbound_tx: &BridgeInboundQueue,
        sessions: &Arc<Mutex<HashMap<String, BridgeSession>>>,
        mut shutdown_rx: watch::Receiver<bool>,
        unauthenticated_permit: CounterGuard,
        session_id: u64,
    ) -> Result<(), String> {
        let authentication_deadline =
            Instant::now() + ExtensionBridgeServer::AUTHENTICATION_TIMEOUT;
        let (mut socket, origin_extension_id) = BridgeHandshake(self.0)
            .accept_websocket(stream, authentication_deadline)
            .await?;
        let Some(extension_id) = BridgeAuth(&mut socket)
            .authenticate(
                self.0,
                &origin_extension_id,
                &mut shutdown_rx,
                authentication_deadline,
            )
            .await?
        else {
            return Ok(());
        };
        drop(unauthenticated_permit);
        bevy_log::info!("extension bridge authenticated");
        let (outbound_tx, outbound_rx) =
            mpsc::channel(ExtensionBridgeServer::MAX_OUTBOUND_MESSAGES);
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let session = BridgeSession {
            session_id,
            outbound_tx,
            queued_bytes: Arc::clone(&queued_bytes),
            cancel_tx,
        };
        let previous = sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(extension_id.clone(), session);
        if let Some(previous) = previous {
            let _ = previous.cancel_tx.send(true);
        }

        let result = match BridgeAuth(&mut socket)
            .write_server_message(&BridgeServerMessage::Ready {
                protocol_version: BRIDGE_PROTOCOL_VERSION,
            })
            .await
        {
            Ok(()) => {
                ConnectionRoute {
                    extension_id: &extension_id,
                    session_id,
                    inbound_tx,
                    outbound_rx,
                    queued_bytes: &queued_bytes,
                    shutdown_rx,
                    cancel_rx,
                }
                .run(&mut socket)
                .await
            }
            Err(error) => Err(error),
        };
        let mut sessions = sessions.lock().unwrap_or_else(|error| error.into_inner());
        if sessions
            .get(&extension_id)
            .is_some_and(|session| session.session_id == session_id)
        {
            sessions.remove(&extension_id);
        }
        drop(sessions);
        result
    }
}

impl BridgeAcceptLoop {
    pub(super) async fn run(self, listener: BridgeListener) {
        let Self {
            identities,
            inbound_tx,
            sessions,
            mut shutdown_rx,
            active_connections,
            unauthenticated_connections,
            next_session_id,
        } = self;
        while !*shutdown_rx.borrow() {
            let accepted = tokio::select! {
                biased;
                () = async { let _ = shutdown_rx.wait_for(|&stopped| stopped).await; } => break,
                accepted = listener.accept() => accepted,
            };
            match accepted {
                Ok(stream) => {
                    let Some(active_permit) = CounterGuard::new(
                        &active_connections,
                        ExtensionBridgeServer::MAX_CONNECTIONS,
                    ) else {
                        continue;
                    };
                    let Some(unauthenticated_permit) = CounterGuard::new(
                        &unauthenticated_connections,
                        ExtensionBridgeServer::MAX_UNAUTHENTICATED_CONNECTIONS,
                    ) else {
                        drop(active_permit);
                        continue;
                    };
                    let identities = identities.clone();
                    let inbound_tx = inbound_tx.clone();
                    let sessions = Arc::clone(&sessions);
                    let shutdown_rx = shutdown_rx.clone();
                    let session_id = next_session_id.fetch_add(1, Ordering::AcqRel).max(1);
                    tokio::spawn(async move {
                        let _active_permit = active_permit;
                        if let Err(error) = BridgeConnection(&identities)
                            .handle(
                                stream,
                                &inbound_tx,
                                &sessions,
                                shutdown_rx,
                                unauthenticated_permit,
                                session_id,
                            )
                            .await
                        {
                            bevy_log::warn!("extension bridge connection failed: {error}");
                        }
                    });
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    bevy_log::warn!("extension bridge accept failed: {error}");
                    break;
                }
            }
        }
    }
}

pub(super) struct CounterGuard {
    pub(super) counter: Arc<AtomicUsize>,
}

impl CounterGuard {
    pub(super) fn new(counter: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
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
