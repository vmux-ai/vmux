use std::collections::{HashMap, HashSet};
use std::future::IntoFuture;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[cfg(test)]
use std::task::Waker;
use std::time::Duration;

use bevy_app::prelude::{App, Plugin, Startup};
use bevy_ecs::prelude::{Commands, Component, Entity, Name, Res, Single};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use vmux_ecs::AsyncRuntime;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use crate::match_pattern::ExtensionMatchPattern;
use crate::platform::BridgeListener;
use crate::protocol::{
    BRIDGE_MAX_FRAME_SIZE, BridgeClientMessage, BridgeServerMessage, ExtensionContextKind,
};

use connection::{BridgeAcceptLoop, SessionRegistryHandle, SessionRegistryLoop};

mod auth;
mod connection;
mod frame;
mod handshake;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BridgeIdentity {
    pub extension_id: String,
    pub profile_id: String,
    pub token: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BridgeAuthorization {
    pub permissions: HashSet<String>,
    pub host_permissions: Vec<ExtensionMatchPattern>,
    pub conformance: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BridgeRegistration {
    pub extension_id: String,
    pub authorization: BridgeAuthorization,
}

#[derive(Clone)]
pub(super) struct BridgeInboundQueue {
    pub(super) sender: ChannelSender<BridgeInbound>,
}

impl From<ChannelSender<BridgeInbound>> for BridgeInboundQueue {
    fn from(sender: ChannelSender<BridgeInbound>) -> Self {
        Self { sender }
    }
}

#[cfg(test)]
impl BridgeInboundQueue {
    fn arm(&self, waker: Waker) {
        self.sender.bind_waker(waker);
    }
}

#[derive(Clone, Debug)]
pub struct BridgeInbound {
    pub extension_id: String,
    pub session_id: u64,
    pub context_id: String,
    pub context_kind: ExtensionContextKind,
    pub message: BridgeClientMessage,
}

#[derive(Clone)]
struct BridgeSession {
    session_id: u64,
    outbound_tx: mpsc::Sender<QueuedServerMessage>,
    queued_bytes: Arc<AtomicUsize>,
    cancel_tx: watch::Sender<bool>,
}

struct QueuedBridgeSend<'a>(&'a BridgeSession, BridgeServerMessage);

impl TryFrom<QueuedBridgeSend<'_>> for () {
    type Error = String;

    fn try_from(
        QueuedBridgeSend(session, message): QueuedBridgeSend<'_>,
    ) -> Result<Self, Self::Error> {
        let bytes = serde_json::to_vec(&message)
            .map_err(|e| e.to_string())?
            .len();
        if bytes > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        session
            .queued_bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |q| {
                q.checked_add(bytes)
                    .filter(|&t| t <= ExtensionBridgeServer::MAX_OUTBOUND_BYTES)
            })
            .map_err(|_| "extension bridge outbound byte queue is full".to_string())?;
        if let Err(error) = session
            .outbound_tx
            .try_send(QueuedServerMessage { message, bytes })
        {
            session.queued_bytes.fetch_sub(bytes, Ordering::AcqRel);
            return Err(error.to_string());
        }
        Ok(())
    }
}

struct QueuedServerMessage {
    message: BridgeServerMessage,
    bytes: usize,
}

pub(super) struct BridgeSessions {
    current: watch::Receiver<HashMap<String, BridgeSession>>,
}

impl Drop for BridgeSessions {
    fn drop(&mut self) {
        for session in self.current.borrow().values() {
            let _ = session.cancel_tx.send(true);
        }
    }
}

pub(super) struct BridgeSend<'a> {
    pub(super) sessions: &'a BridgeSessions,
    pub(super) extension_id: &'a str,
    pub(super) message: BridgeServerMessage,
}

impl TryFrom<BridgeSend<'_>> for () {
    type Error = String;

    fn try_from(request: BridgeSend<'_>) -> Result<Self, Self::Error> {
        let sessions = request.sessions.current.borrow();
        let sender = sessions
            .get(request.extension_id)
            .ok_or_else(|| format!("extension {} is not connected", request.extension_id))?;
        <()>::try_from(QueuedBridgeSend(sender, request.message))
    }
}

pub(super) struct SessionSend<'a> {
    pub(super) sessions: &'a BridgeSessions,
    pub(super) extension_id: &'a str,
    pub(super) session_id: u64,
    pub(super) message: BridgeServerMessage,
}

impl TryFrom<SessionSend<'_>> for () {
    type Error = String;

    fn try_from(request: SessionSend<'_>) -> Result<Self, Self::Error> {
        let sessions = request.sessions.current.borrow();
        let session = sessions
            .get(request.extension_id)
            .filter(|session| session.session_id == request.session_id)
            .ok_or_else(|| {
                format!(
                    "extension {} session is no longer active",
                    request.extension_id
                )
            })?;
        <()>::try_from(QueuedBridgeSend(session, request.message))
    }
}

pub(super) struct SessionIsCurrent(pub(super) bool);

impl From<(&BridgeSessions, &str, u64)> for SessionIsCurrent {
    fn from((sessions, extension_id, session_id): (&BridgeSessions, &str, u64)) -> Self {
        Self(
            sessions
                .current
                .borrow()
                .get(extension_id)
                .is_some_and(|session| session.session_id == session_id),
        )
    }
}

#[derive(Component)]
pub struct ExtensionBridgeServer {
    pub(super) endpoint: String,
    pub(super) identities: HashMap<String, BridgeIdentity>,
    pub(super) authorizations: HashMap<String, BridgeAuthorization>,
    pub(super) conformance: HashSet<String>,
    pub(super) inbound_queue: BridgeInboundQueue,
    pub(super) inbound_rx: AsyncChannel<BridgeInbound>,
    pub(super) sessions: BridgeSessions,
    shutdown_tx: watch::Sender<bool>,
    accept_task: Option<JoinHandle<()>>,
    _runtime: AsyncRuntime,
}

pub(super) struct ExtensionBridgePlugin {
    profile: String,
    registrations: Vec<BridgeRegistration>,
}

impl ExtensionBridgePlugin {
    pub(super) fn new(profile: String, registrations: Vec<BridgeRegistration>) -> Self {
        Self {
            profile,
            registrations,
        }
    }
}

impl Plugin for ExtensionBridgePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().spawn((
            Name::new("Extension bridge"),
            ExtensionBridgeStartup {
                profile: self.profile.clone(),
                registrations: self.registrations.clone(),
            },
        ));
        app.add_systems(Startup, start);
    }
}

#[derive(Component)]
struct ExtensionBridgeStartup {
    profile: String,
    registrations: Vec<BridgeRegistration>,
}

fn start(
    mut commands: Commands,
    startup: Single<(Entity, &ExtensionBridgeStartup)>,
    runtime: Option<Res<AsyncRuntime>>,
) {
    let (entity, startup) = startup.into_inner();
    commands.entity(entity).remove::<ExtensionBridgeStartup>();
    match ExtensionBridgeServer::try_from((
        startup.profile.as_str(),
        startup.registrations.clone(),
        runtime.as_deref().cloned(),
    )) {
        Ok(server) => {
            commands.entity(entity).insert(server);
        }
        Err(error) => {
            bevy_log::error!("failed to start extension bridge: {error}");
        }
    }
}

impl ExtensionBridgeServer {
    const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);
    const AUTHENTICATION_TIMEOUT: Duration = Duration::from_secs(5);
    const IO_TIMEOUT: Duration = Duration::from_secs(5);
    const READ_BUFFER_SIZE: usize = 4 * 1024;
    const WRITE_BUFFER_SIZE: usize = 4 * 1024;
    const MAX_WRITE_BUFFER_SIZE: usize = 1024 * 1024;
    const MAX_INBOUND_MESSAGES: usize = 64;
    const MAX_OUTBOUND_MESSAGES: usize = 64;
    const MAX_OUTBOUND_BYTES: usize = 4 * 1024 * 1024;
    const MAX_CONNECTIONS: usize = 64;
    const MAX_UNAUTHENTICATED_CONNECTIONS: usize = 8;

    #[cfg(test)]
    pub fn start<I, S>(profile: impl Into<String>, extension_ids: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::start_registered(
            profile,
            extension_ids
                .into_iter()
                .map(|extension_id| BridgeRegistration {
                    extension_id: extension_id.as_ref().to_string(),
                    authorization: BridgeAuthorization::default(),
                }),
        )
    }

    #[cfg(test)]
    pub fn start_registered<I>(profile: impl Into<String>, registrations: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = BridgeRegistration>,
    {
        let profile = profile.into();
        Self::try_from((profile.as_str(), registrations.into_iter().collect(), None))
    }
}

impl TryFrom<(&str, Vec<BridgeRegistration>, Option<AsyncRuntime>)> for ExtensionBridgeServer {
    type Error = String;

    fn try_from(
        (profile, registrations, runtime): (&str, Vec<BridgeRegistration>, Option<AsyncRuntime>),
    ) -> Result<Self, Self::Error> {
        let identities = registrations
            .iter()
            .map(|registration| {
                let extension_id = registration.extension_id.clone();
                (
                    extension_id.clone(),
                    BridgeIdentity {
                        extension_id,
                        profile_id: profile.to_string(),
                        token: uuid::Uuid::new_v4().to_string(),
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        let mut conformance = HashSet::new();
        for registration in &registrations {
            if registration.authorization.conformance {
                conformance.insert(registration.extension_id.clone());
            }
        }
        let authorizations = registrations
            .into_iter()
            .map(|registration| (registration.extension_id, registration.authorization))
            .collect::<HashMap<_, _>>();
        let runtime = runtime.unwrap_or_default();
        let listener = {
            let _guard = runtime.handle.enter();
            BridgeListener::try_from(())?
        };
        let endpoint = listener.endpoint.clone();
        let (inbound_tx, inbound_rx) =
            ChannelSender::bounded(ExtensionBridgeServer::MAX_INBOUND_MESSAGES);
        let inbound_tx = BridgeInboundQueue::from(inbound_tx);
        let inbound_queue = inbound_tx.clone();
        let (sessions_tx, sessions_rx) = watch::channel(HashMap::new());
        let (register_tx, register_rx) =
            mpsc::unbounded_channel::<(String, BridgeSession, oneshot::Sender<()>)>();
        let (unregister_tx, unregister_rx) = mpsc::unbounded_channel::<(String, u64)>();
        let sessions = BridgeSessions {
            current: sessions_rx,
        };
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let unauthenticated_connections = Arc::new(AtomicUsize::new(0));
        let next_session_id = Arc::new(AtomicU64::new(1));
        let task_identities = identities.clone();
        runtime.handle.spawn(
            SessionRegistryLoop {
                sessions: sessions_tx,
                register_rx,
                unregister_rx,
                shutdown_rx: shutdown_rx.clone(),
            }
            .into_future(),
        );
        let task_sessions = SessionRegistryHandle {
            register: register_tx,
            unregister: unregister_tx,
        };
        let accept_task = runtime.handle.spawn(
            BridgeAcceptLoop {
                listener,
                identities: task_identities,
                inbound_tx,
                sessions: task_sessions,
                shutdown_rx,
                active_connections,
                unauthenticated_connections,
                next_session_id,
            }
            .into_future(),
        );
        Ok(Self {
            endpoint,
            identities,
            authorizations,
            conformance,
            inbound_queue,
            inbound_rx,
            sessions,
            shutdown_tx,
            accept_task: Some(accept_task),
            _runtime: runtime,
        })
    }
}

impl Drop for ExtensionBridgeServer {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
    }
}
