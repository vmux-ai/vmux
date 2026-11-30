use std::collections::{HashMap, HashSet};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use bevy::prelude::Component;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use polling::{Event, Poller};

use crate::match_pattern::ExtensionMatchPattern;
use crate::protocol::{
    BRIDGE_MAX_FRAME_SIZE, BridgeClientMessage, BridgeServerMessage, ExtensionContextKind,
};

use connection::{BridgeAcceptLoop, CounterGuard};

mod auth;
mod connection;
mod frame;
mod handshake;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeIdentity {
    pub extension_id: String,
    pub profile_id: String,
    pub token: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeAuthorization {
    pub permissions: HashSet<String>,
    pub host_permissions: Vec<ExtensionMatchPattern>,
    pub conformance: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeRegistration {
    pub extension_id: String,
    pub authorization: BridgeAuthorization,
}

#[derive(Clone)]
struct BridgeWake(Arc<dyn Fn() + Send + Sync>);

impl BridgeWake {
    fn event_loop(proxy: &EventLoopProxyWrapper) -> Self {
        let proxy = (**proxy).clone();
        Self(Arc::new(move || {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }))
    }

    fn wake(&self) {
        (self.0)();
    }
}

#[derive(Clone)]
struct BridgeInboundQueue {
    sender: crossbeam_channel::Sender<BridgeInbound>,
    wake: Arc<Mutex<Option<BridgeWake>>>,
}

impl From<crossbeam_channel::Sender<BridgeInbound>> for BridgeInboundQueue {
    fn from(sender: crossbeam_channel::Sender<BridgeInbound>) -> Self {
        Self {
            sender,
            wake: Arc::new(Mutex::new(None)),
        }
    }
}

impl BridgeInboundQueue {
    fn arm(&self, wake: BridgeWake) {
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = Some(wake);
    }

    fn push(&self, inbound: BridgeInbound) -> Result<(), String> {
        self.sender
            .try_send(inbound)
            .map_err(|error| format!("extension bridge inbound queue failed: {error}"))?;
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake.wake();
        }
        Ok(())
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
    outbound_tx: crossbeam_channel::Sender<QueuedServerMessage>,
    queued_bytes: Arc<AtomicUsize>,
    poller: Arc<Poller>,
    cancelled: Arc<AtomicBool>,
}

struct QueuedServerMessage {
    message: BridgeServerMessage,
    bytes: usize,
}

#[derive(Component)]
pub struct ExtensionBridgeServer {
    endpoint: String,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    identities: HashMap<String, BridgeIdentity>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    authorizations: HashMap<String, BridgeAuthorization>,
    conformance: HashSet<String>,
    inbound_queue: BridgeInboundQueue,
    inbound_rx: crossbeam_channel::Receiver<BridgeInbound>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    sessions: Arc<Mutex<HashMap<String, BridgeSession>>>,
    shutdown: Arc<AtomicBool>,
    accept_poller: Arc<Poller>,
    accept_worker: Option<JoinHandle<()>>,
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

impl bevy::prelude::Plugin for ExtensionBridgePlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
        app.world_mut().spawn((
            bevy::prelude::Name::new("Extension bridge"),
            ExtensionBridgeStartup {
                profile: self.profile.clone(),
                registrations: self.registrations.clone(),
            },
        ));
        app.add_systems(bevy::prelude::Startup, start);
    }
}

#[derive(Component)]
struct ExtensionBridgeStartup {
    profile: String,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    registrations: Vec<BridgeRegistration>,
}

fn start(
    mut commands: bevy::prelude::Commands,
    startup: bevy::prelude::Single<(bevy::prelude::Entity, &ExtensionBridgeStartup)>,
) {
    let (entity, startup) = startup.into_inner();
    let server = ExtensionBridgeServer::new(&startup.profile, startup.registrations.clone())
        .unwrap_or_else(|error| panic!("failed to start extension bridge: {error}"));
    commands
        .entity(entity)
        .remove::<ExtensionBridgeStartup>()
        .insert(server);
}

impl ExtensionBridgeServer {
    const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);
    const AUTHENTICATION_TIMEOUT: Duration = Duration::from_secs(5);
    const IO_TIMEOUT: Duration = Duration::from_secs(5);
    const READ_DRAIN_TIMEOUT: Duration = Duration::from_millis(1);
    const READ_BUFFER_SIZE: usize = 4 * 1024;
    const WRITE_BUFFER_SIZE: usize = 4 * 1024;
    const MAX_WRITE_BUFFER_SIZE: usize = 1024 * 1024;
    const MAX_INBOUND_MESSAGES: usize = 64;
    const MAX_OUTBOUND_MESSAGES: usize = 64;
    const MAX_OUTBOUND_BYTES: usize = 4 * 1024 * 1024;
    const MAX_CONNECTIONS: usize = 64;
    const MAX_UNAUTHENTICATED_CONNECTIONS: usize = 8;
    const SOCKET_EVENT_KEY: usize = 1;

    fn new(profile: &str, registrations: Vec<BridgeRegistration>) -> Result<Self, String> {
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
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let endpoint = format!(
            "ws://{}",
            listener.local_addr().map_err(|error| error.to_string())?
        );
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let accept_poller = Arc::new(Poller::new().map_err(|error| error.to_string())?);
        unsafe {
            accept_poller
                .add(
                    &listener,
                    Event::readable(ExtensionBridgeServer::SOCKET_EVENT_KEY),
                )
                .map_err(|error| error.to_string())?;
        }
        let (inbound_tx, inbound_rx) =
            crossbeam_channel::bounded(ExtensionBridgeServer::MAX_INBOUND_MESSAGES);
        let inbound_tx = BridgeInboundQueue::from(inbound_tx);
        let inbound_queue = inbound_tx.clone();
        let sessions = Arc::new(Mutex::new(HashMap::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let active_connections = Arc::new(AtomicUsize::new(0));
        let unauthenticated_connections = Arc::new(AtomicUsize::new(0));
        let next_session_id = Arc::new(AtomicU64::new(1));
        let thread_identities = identities.clone();
        let thread_sessions = Arc::clone(&sessions);
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_accept_poller = Arc::clone(&accept_poller);
        let accept_worker = std::thread::Builder::new()
            .name("extension-bridge-accept".into())
            .spawn(move || {
                BridgeAcceptLoop {
                    identities: thread_identities,
                    inbound_tx,
                    sessions: thread_sessions,
                    shutdown: thread_shutdown,
                    active_connections,
                    unauthenticated_connections,
                    poller: thread_accept_poller,
                    next_session_id,
                }
                .run(listener);
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            endpoint,
            identities,
            authorizations,
            conformance,
            inbound_queue,
            inbound_rx,
            sessions,
            shutdown,
            accept_poller,
            accept_worker: Some(accept_worker),
        })
    }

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
        Self::new(&profile, registrations.into_iter().collect())
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn identity(&self, extension_id: &str) -> Option<&BridgeIdentity> {
        self.identities.get(extension_id)
    }

    pub fn authorization(&self, extension_id: &str) -> Option<&BridgeAuthorization> {
        self.authorizations.get(extension_id)
    }

    pub(super) fn project_authorizations(
        &mut self,
        mut authorizations: HashMap<String, BridgeAuthorization>,
    ) -> Vec<String> {
        for (id, authorization) in &mut authorizations {
            authorization.conformance = self.conformance.contains(id);
        }
        let mut changed = Vec::new();
        for (id, before) in &self.authorizations {
            if authorizations.get(id) != Some(before) {
                changed.push(id.clone());
            }
        }
        self.authorizations = authorizations;
        changed
    }

    pub(crate) fn arm_wake(&self, proxy: &EventLoopProxyWrapper) {
        self.inbound_queue.arm(BridgeWake::event_loop(proxy));
    }

    pub fn try_recv(&self) -> Result<BridgeInbound, crossbeam_channel::TryRecvError> {
        self.inbound_rx.try_recv()
    }

    pub fn send(&self, extension_id: &str, message: BridgeServerMessage) -> Result<(), String> {
        let sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let sender = sessions
            .get(extension_id)
            .ok_or_else(|| format!("extension {extension_id} is not connected"))?;
        ExtensionBridgeServer::queue_session_message(sender, message)
    }

    pub fn send_to_session(
        &self,
        extension_id: &str,
        session_id: u64,
        message: BridgeServerMessage,
    ) -> Result<(), String> {
        let sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let session = sessions
            .get(extension_id)
            .filter(|session| session.session_id == session_id)
            .ok_or_else(|| format!("extension {extension_id} session is no longer active"))?;
        ExtensionBridgeServer::queue_session_message(session, message)
    }

    pub fn is_current_session(&self, extension_id: &str, session_id: u64) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(extension_id)
            .is_some_and(|session| session.session_id == session_id)
    }

    fn queue_session_message(
        session: &BridgeSession,
        message: BridgeServerMessage,
    ) -> Result<(), String> {
        let bytes = serde_json::to_vec(&message)
            .map_err(|error| error.to_string())?
            .len();
        if bytes > BRIDGE_MAX_FRAME_SIZE {
            return Err("extension bridge outbound frame exceeds size limit".into());
        }
        session
            .queued_bytes
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |queued| {
                queued
                    .checked_add(bytes)
                    .filter(|total| *total <= Self::MAX_OUTBOUND_BYTES)
            })
            .map_err(|_| "extension bridge outbound byte queue is full".to_string())?;
        if let Err(error) = session
            .outbound_tx
            .try_send(QueuedServerMessage { message, bytes })
        {
            session.queued_bytes.fetch_sub(bytes, Ordering::AcqRel);
            return Err(error.to_string());
        }
        session.poller.notify().map_err(|error| error.to_string())
    }

    fn try_acquire(counter: &Arc<AtomicUsize>, limit: usize) -> Option<CounterGuard> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < limit).then_some(count + 1)
            })
            .ok()
            .map(|_| CounterGuard {
                counter: Arc::clone(counter),
            })
    }
}

impl Drop for ExtensionBridgeServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.accept_poller.notify();
        {
            let sessions = self
                .sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            for session in sessions.values() {
                session.cancelled.store(true, Ordering::Release);
                let _ = session.poller.notify();
            }
        }
        if let Some(worker) = self.accept_worker.take() {
            let _ = worker.join();
        }
    }
}
