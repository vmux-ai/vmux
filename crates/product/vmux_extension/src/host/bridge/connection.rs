use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::io::ErrorKind;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::platform::{BridgeListener, BridgeStream};
use crate::protocol::{BRIDGE_PROTOCOL_VERSION, BridgeServerMessage};

use super::auth::{BridgeAuth, BridgeFrameWrite};
use super::frame::ConnectionRoute;
use super::handshake::BridgeHandshake;
use super::{BridgeIdentity, BridgeInboundQueue, BridgeSession, ExtensionBridgeServer};

pub(super) struct BridgeAcceptLoop {
    pub(super) listener: BridgeListener,
    pub(super) identities: HashMap<String, BridgeIdentity>,
    pub(super) inbound_tx: BridgeInboundQueue,
    pub(super) sessions: Arc<Mutex<HashMap<String, BridgeSession>>>,
    pub(super) shutdown_rx: watch::Receiver<bool>,
    pub(super) active_connections: Arc<AtomicUsize>,
    pub(super) unauthenticated_connections: Arc<AtomicUsize>,
    pub(super) next_session_id: Arc<AtomicU64>,
}

struct BridgeConnection {
    identities: HashMap<String, BridgeIdentity>,
    stream: BridgeStream,
    inbound_tx: BridgeInboundQueue,
    sessions: Arc<Mutex<HashMap<String, BridgeSession>>>,
    shutdown_rx: watch::Receiver<bool>,
    unauthenticated_permit: CounterGuard,
    session_id: u64,
}

impl IntoFuture for BridgeConnection {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            identities,
            stream,
            inbound_tx,
            sessions,
            mut shutdown_rx,
            unauthenticated_permit,
            session_id,
        } = self;
        Box::pin(async move {
            let authentication_deadline =
                Instant::now() + ExtensionBridgeServer::AUTHENTICATION_TIMEOUT;
            let (mut socket, origin_extension_id) = BridgeHandshake {
                identities: &identities,
                stream,
                deadline: authentication_deadline,
            }
            .await?;
            let Some(extension_id) = BridgeAuth {
                socket: &mut socket,
                identities: &identities,
                origin: &origin_extension_id,
                shutdown_rx: &mut shutdown_rx,
                deadline: authentication_deadline,
            }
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

            let ready = BridgeServerMessage::Ready {
                protocol_version: BRIDGE_PROTOCOL_VERSION,
            };
            let ready_result = match BridgeFrameWrite::try_from((&mut socket, &ready)) {
                Ok(write) => write.await,
                Err(error) => Err(error),
            };
            let result = match ready_result {
                Ok(()) => {
                    ConnectionRoute {
                        extension_id: &extension_id,
                        session_id,
                        inbound_tx: &inbound_tx,
                        outbound_rx,
                        queued_bytes: &queued_bytes,
                        shutdown_rx,
                        cancel_rx,
                        socket: &mut socket,
                    }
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
        })
    }
}

impl IntoFuture for BridgeAcceptLoop {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            listener,
            identities,
            inbound_tx,
            sessions,
            mut shutdown_rx,
            active_connections,
            unauthenticated_connections,
            next_session_id,
        } = self;
        Box::pin(async move {
            while !*shutdown_rx.borrow() {
                let accepted = tokio::select! {
                    biased;
                    () = async { let _ = shutdown_rx.wait_for(|&stopped| stopped).await; } => break,
                    accepted = &listener => accepted,
                };
                match accepted {
                    Ok(stream) => {
                        let Ok(active_permit) = CounterGuard::try_from((
                            &active_connections,
                            ExtensionBridgeServer::MAX_CONNECTIONS,
                        )) else {
                            continue;
                        };
                        let Ok(unauthenticated_permit) = CounterGuard::try_from((
                            &unauthenticated_connections,
                            ExtensionBridgeServer::MAX_UNAUTHENTICATED_CONNECTIONS,
                        )) else {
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
                            if let Err(error) = (BridgeConnection {
                                identities,
                                stream,
                                inbound_tx,
                                sessions,
                                shutdown_rx,
                                unauthenticated_permit,
                                session_id,
                            })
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
        })
    }
}

pub(super) struct CounterGuard {
    pub(super) counter: Arc<AtomicUsize>,
}

impl TryFrom<(&Arc<AtomicUsize>, usize)> for CounterGuard {
    type Error = ();

    fn try_from((counter, limit): (&Arc<AtomicUsize>, usize)) -> Result<Self, Self::Error> {
        counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |c| {
                (c < limit).then_some(c + 1)
            })
            .map_err(|_| ())?;
        Ok(Self {
            counter: Arc::clone(counter),
        })
    }
}

impl Drop for CounterGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}
