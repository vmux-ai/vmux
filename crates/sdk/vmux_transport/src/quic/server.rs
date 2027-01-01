use std::collections::HashMap;
use std::fmt;
use std::future::IntoFuture;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
pub use bytes::Bytes;
use peer::{
    HandshakeOutcome, IncomingAttempt, PeerClosed, PeerLifecyclePlugin, PeerSlotFilter,
    PendingHandshake, ServerRuntime,
};
pub use peer::{
    QuicClosePeer, QuicFinishStream, QuicFrameReceived, QuicPeer, QuicPeerConnected,
    QuicPeerDisconnected, QuicSendFrame, QuicSendRejected,
};
use quinn::crypto::rustls::HandshakeData;
pub use quinn::{Connection, Endpoint, ServerConfig};
use stream::{AcceptTask, HandshakeTask, PeerTask, TaskGuard};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use vmux_ecs::AsyncTaskHandle;
use vmux_ecs::channel::{AsyncChannelPlugin, ChannelWake, MessageSender};
pub use vmux_ecs::{AsyncRuntime, AsyncRuntimePlugin};
use vmux_ecs::{ShutdownBarrier, ShutdownPhase, ShutdownPlugin, ShutdownState};
use vmux_time::{Clock, Instant, RateLimitPlugin};
pub use vmux_time::{RateLimitDecision, RateLimitPolicy, RateLimiter};

pub use crate::framing::{
    Frame, FrameError, FrameStream, LengthPrefixed, LengthPrefixedRead, LengthPrefixedWrite,
};
pub use crate::quic::endpoint::{QuicClientEndpoint, QuicServerConfig, SelfSignedIdentity, Trust};

mod peer;
mod stream;

pub struct QuicServerPlugin;

impl Plugin for QuicServerPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<ServerInstalled>() {
            return;
        }
        app.init_resource::<ServerInstalled>()
            .add_plugins((
                ShutdownPlugin,
                RateLimitPlugin::<IpAddr>::default(),
                AsyncChannelPlugin::message::<IncomingAttempt>().bounded(256),
                AsyncChannelPlugin::message::<HandshakeOutcome>(),
                AsyncChannelPlugin::message::<QuicFrameReceived>().bounded(1024),
                AsyncChannelPlugin::message::<PeerClosed>(),
            ))
            .add_message::<QuicPeerConnected>()
            .add_message::<QuicPeerDisconnected>()
            .add_message::<QuicSendFrame>()
            .add_message::<QuicSendRejected>()
            .add_message::<QuicFinishStream>()
            .add_message::<QuicClosePeer>()
            .configure_sets(
                Update,
                (
                    QuicServerSet::Accept,
                    QuicServerSet::Receive,
                    QuicServerSet::Reap,
                )
                    .chain(),
            )
            .add_plugins(PeerLifecyclePlugin)
            .add_systems(
                Update,
                (
                    (start_servers, accept_incoming)
                        .chain()
                        .in_set(QuicServerSet::Accept),
                    complete_handshakes
                        .in_set(QuicServerSet::Receive)
                        .in_set(HandshakeSet),
                ),
            );
    }
}

#[vmux_ecs::system_set]
pub(super) struct HandshakeSet;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ServerInstalled;

#[vmux_ecs::system_set]
pub enum QuicServerSet {
    Accept,
    Receive,
    Reap,
}

#[derive(Resource, Clone, Debug)]
pub struct QuicRuntime(pub Handle);

impl From<Handle> for QuicRuntime {
    fn from(handle: Handle) -> Self {
        Self(handle)
    }
}

#[derive(Component)]
#[component(on_remove = clear_state)]
pub struct QuicServer {
    pub addr: Option<SocketAddr>,
    pub server_config: Option<ServerConfig>,
    pub endpoint: Option<Endpoint>,
    pub runtime: Option<Handle>,
    pub max_peers: usize,
    pub max_frame_bytes: usize,
    pub handshake_timeout: Duration,
    pub rate_limit: Option<RateLimitPolicy>,
    pub framed_streams: bool,
}

impl QuicServer {
    pub const DEFAULT_MAX_PEERS: usize = 256;
    pub const DEFAULT_MAX_FRAME_BYTES: usize = 1024 * 1024;
    pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
}

impl Default for QuicServer {
    fn default() -> Self {
        Self {
            addr: None,
            server_config: None,
            endpoint: None,
            runtime: None,
            max_peers: Self::DEFAULT_MAX_PEERS,
            max_frame_bytes: Self::DEFAULT_MAX_FRAME_BYTES,
            handshake_timeout: Self::DEFAULT_HANDSHAKE_TIMEOUT,
            rate_limit: None,
            framed_streams: true,
        }
    }
}

impl From<(SocketAddr, ServerConfig)> for QuicServer {
    fn from((addr, server_config): (SocketAddr, ServerConfig)) -> Self {
        Self {
            addr: Some(addr),
            server_config: Some(server_config),
            ..Self::default()
        }
    }
}

impl From<Endpoint> for QuicServer {
    fn from(endpoint: Endpoint) -> Self {
        let addr = endpoint.local_addr().ok();
        Self {
            addr,
            endpoint: Some(endpoint),
            ..Self::default()
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct QuicServerBound(pub SocketAddr);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct QuicServerError(pub String);

impl From<String> for QuicServerError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for QuicServerError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl fmt::Display for QuicServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn clear_state(mut world: DeferredWorld, context: HookContext) {
    world.commands().entity(context.entity).try_remove::<(
        ServerRuntime,
        QuicServerBound,
        QuicServerError,
        ShutdownBarrier,
        RateLimiter<IpAddr>,
    )>();
}

fn start_servers(
    mut pending: Populated<
        (Entity, &mut QuicServer, Option<&RateLimiter<IpAddr>>),
        (Without<ServerRuntime>, Without<QuicServerError>),
    >,
    default_runtime: Option<Res<QuicRuntime>>,
    shared_runtime: Option<Res<AsyncRuntime>>,
    incoming_tx: Res<MessageSender<IncomingAttempt>>,
    wake: Option<Res<ChannelWake>>,
    shutdown: Option<Res<ShutdownState>>,
    mut commands: Commands,
) {
    if shutdown.is_some_and(|state| state.phase != ShutdownPhase::Running) {
        return;
    }
    for (entity, mut server, existing_limiter) in &mut pending {
        let handle = if let Some(handle) = &server.runtime {
            Ok(handle.clone())
        } else if let Some(runtime) = default_runtime.as_deref() {
            Ok(runtime.0.clone())
        } else if let Some(runtime) = shared_runtime.as_deref() {
            Ok(runtime.handle.clone())
        } else {
            Handle::try_current()
                .map_err(|_| "no tokio runtime available for QUIC server".to_string())
        };
        let handle = match handle {
            Ok(handle) => handle,
            Err(message) => {
                commands
                    .entity(entity)
                    .insert(QuicServerError::from(message));
                continue;
            }
        };
        let bound = (|| -> Result<(Endpoint, SocketAddr), String> {
            let endpoint = if let Some(endpoint) = server.endpoint.take() {
                endpoint
            } else if let (Some(addr), Some(config)) = (server.addr, server.server_config.take()) {
                let _guard = handle.enter();
                Endpoint::server(config, addr)
                    .map_err(|error| format!("failed to bind {addr}: {error}"))?
            } else {
                return Err("QUIC server endpoint already consumed".to_string());
            };
            let local_addr = endpoint
                .local_addr()
                .map_err(|error| format!("failed to read endpoint local address: {error}"))?;
            Ok((endpoint, local_addr))
        })();
        let (endpoint, local_addr) = match bound {
            Ok(bound) => bound,
            Err(message) => {
                commands
                    .entity(entity)
                    .insert(QuicServerError::from(message));
                continue;
            }
        };
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (drain_waker, _) = watch::channel(wake.as_ref().map(|wake| wake.0.clone()));
        let accept_task = AsyncTaskHandle::from(
            handle.spawn(
                AcceptTask {
                    server: entity,
                    endpoint: endpoint.clone(),
                    sender: incoming_tx.clone(),
                    shutdown: shutdown_rx,
                }
                .into_future(),
            ),
        );
        let mut target = commands.entity(entity);
        target.insert((
            QuicServerBound(local_addr),
            ServerRuntime {
                endpoint,
                runtime: handle,
                accept_task: Some(accept_task),
                shutdown: shutdown_tx,
                active_tasks: Arc::new(AtomicUsize::new(0)),
                drain_waker,
                max_peers: server.max_peers.max(1),
                max_frame_bytes: server.max_frame_bytes,
                handshake_timeout: server.handshake_timeout,
                framed_streams: server.framed_streams,
            },
        ));
        if existing_limiter.is_none()
            && let Some(policy) = server.rate_limit
        {
            target.insert(RateLimiter::<IpAddr>::from(policy));
        }
    }
}

fn accept_incoming(
    mut attempts: MessageMutator<IncomingAttempt>,
    servers: Query<&ServerRuntime>,
    slots: Query<&ChildOf, PeerSlotFilter>,
    clock: Res<Clock>,
    mut rate_limiters: Query<&mut RateLimiter<IpAddr>>,
    handshake_tx: Res<MessageSender<HandshakeOutcome>>,
    shutdown: Option<Res<ShutdownState>>,
    mut commands: Commands,
) {
    let draining = shutdown.is_some_and(|state| state.phase != ShutdownPhase::Running);
    let mut counts: HashMap<Entity, usize> = HashMap::new();
    for parent in &slots {
        *counts.entry(parent.parent()).or_insert(0) += 1;
    }
    for attempt in attempts.read() {
        let Some(incoming) = attempt.incoming.take() else {
            continue;
        };
        if draining {
            incoming.refuse();
            continue;
        }
        let Ok(runtime) = servers.get(attempt.server) else {
            incoming.refuse();
            continue;
        };
        let remote_ip = incoming.remote_address().ip();
        if let Ok(mut limiter) = rate_limiters.get_mut(attempt.server)
            && !RateLimitDecision::from((&mut *limiter, Instant::from(&*clock), remote_ip)).allowed
        {
            tracing::debug!(%remote_ip, "QUIC connection refused: rate limit exceeded");
            incoming.refuse();
            continue;
        }
        let count = counts.entry(attempt.server).or_insert(0);
        if *count >= runtime.max_peers {
            tracing::debug!(%remote_ip, "QUIC connection refused: max peers reached");
            incoming.refuse();
            continue;
        }
        let peer = commands
            .spawn((ChildOf(attempt.server), PendingHandshake))
            .id();
        let guard = TaskGuard::from((&runtime.active_tasks, &runtime.drain_waker));
        let task = AsyncTaskHandle::from(
            runtime.runtime.spawn(
                HandshakeTask {
                    server: attempt.server,
                    peer,
                    timeout: runtime.handshake_timeout,
                    incoming,
                    sender: handshake_tx.clone(),
                    guard,
                }
                .into_future(),
            ),
        );
        commands.entity(peer).insert(task);
        *count += 1;
    }
}

fn complete_handshakes(
    mut outcomes: MessageMutator<HandshakeOutcome>,
    pending: Query<(), With<PendingHandshake>>,
    servers: Query<&ServerRuntime>,
    frames_tx: Res<MessageSender<QuicFrameReceived>>,
    closed_tx: Res<MessageSender<PeerClosed>>,
    mut connected: MessageWriter<QuicPeerConnected>,
    shutdown: Option<Res<ShutdownState>>,
    mut commands: Commands,
) {
    let draining = shutdown.is_some_and(|state| state.phase != ShutdownPhase::Running);
    for outcome in outcomes.read() {
        let Some(result) = outcome.result.take() else {
            continue;
        };
        if !pending.contains(outcome.peer) {
            if let Ok(connection) = result {
                connection.close(0u32.into(), b"cancelled");
            }
            continue;
        }
        let Ok(runtime) = servers.get(outcome.server) else {
            if let Ok(connection) = result {
                connection.close(0u32.into(), b"server closed");
            }
            commands.entity(outcome.peer).try_despawn();
            continue;
        };
        if draining {
            if let Ok(connection) = result {
                connection.close(0u32.into(), b"shutdown");
            }
            commands.entity(outcome.peer).try_despawn();
            continue;
        }
        match result {
            Ok(connection) => {
                let remote_addr = connection.remote_address();
                let alpn = connection
                    .handshake_data()
                    .and_then(|data| data.downcast::<HandshakeData>().ok())
                    .and_then(|data| data.protocol);
                let (send_tx, send_rx) = mpsc::channel(256);
                let (finish_tx, finish_rx) = mpsc::channel(64);
                let (clear_tx, clear_rx) = watch::channel(false);
                let guard = TaskGuard::from((&runtime.active_tasks, &runtime.drain_waker));
                let peer_task = AsyncTaskHandle::from(
                    runtime.runtime.spawn(
                        PeerTask {
                            server: outcome.server,
                            peer: outcome.peer,
                            connection: connection.clone(),
                            send_rx,
                            finish_rx,
                            clear_rx,
                            framed_streams: runtime.framed_streams,
                            max_frame_bytes: runtime.max_frame_bytes,
                            frames: frames_tx.clone(),
                            closed: closed_tx.clone(),
                            guard,
                        }
                        .into_future(),
                    ),
                );
                commands
                    .entity(outcome.peer)
                    .remove::<PendingHandshake>()
                    .insert((
                        QuicPeer {
                            remote_addr,
                            alpn,
                            connection,
                            max_frame_bytes: runtime.max_frame_bytes,
                            send_tx,
                            finish_tx,
                            clear_tx,
                        },
                        peer_task,
                    ));
                connected.write(QuicPeerConnected {
                    server: outcome.server,
                    peer: outcome.peer,
                    remote_addr,
                });
            }
            Err(error) => {
                tracing::debug!(%error, "QUIC handshake failed");
                commands.entity(outcome.peer).try_despawn();
            }
        }
    }
}
