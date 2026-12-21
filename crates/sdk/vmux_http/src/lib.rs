use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
pub use message::{HttpReply, HttpRequest, HttpResponder, HttpResponse};
use platform::{AcceptConfig, HttpAccept, HttpHost, HttpPlatform};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
#[cfg(feature = "ui-bridge")]
pub use ui_bridge::{WebSession, WebSessionOps, WebSessionOutbox};
use vmux_channel::{AsyncChannelPlugin, ChannelWake, SpawnReceiver};
use vmux_ecs::{
    Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPhase, ShutdownPlugin, ShutdownSet,
    ShutdownState,
};
use vmux_task::TokioTask;
pub use vmux_task::{TokioRuntime, TokioRuntimePlugin};
#[cfg(any(feature = "web", feature = "ui-bridge"))]
pub use web::{WebConfig, WebDocument, WebPlugin, WebRequest, WebResponder, WebServer, WebSet};

#[cfg(feature = "client")]
pub mod client;
mod message;
mod platform;
#[cfg(test)]
mod tests;
#[cfg(feature = "ui-bridge")]
mod ui_bridge;
#[cfg(any(feature = "web", feature = "ui-bridge"))]
mod web;

pub(crate) type IncomingRequest = (ChildOf, HttpRequest, HttpResponder);

pub struct HttpServerPlugin;

impl Plugin for HttpServerPlugin {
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
                AsyncChannelPlugin::spawn::<IncomingRequest>().components(),
            ))
            .configure_sets(
                Update,
                (
                    HttpServerSet::Accept,
                    HttpServerSet::Serve,
                    HttpServerSet::Reap,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    start_servers.in_set(HttpServerSet::Accept),
                    reap_responded.in_set(HttpServerSet::Reap),
                ),
            )
            .add_systems(PostUpdate, sync_shutdown_barriers)
            .add_systems(Shutdown, begin_shutdown.in_set(ShutdownSet::Drain))
            .add_systems(
                ShutdownComplete,
                finish_shutdown.in_set(ShutdownSet::Complete),
            );
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ServerInstalled;

#[vmux_ecs::system_set]
pub enum HttpServerSet {
    Accept,
    Serve,
    Reap,
}

#[derive(Resource, Clone, Debug)]
pub struct HttpRuntime(pub Handle);

impl HttpRuntime {
    pub fn new(handle: Handle) -> Self {
        Self(handle)
    }
}

#[derive(Component)]
#[component(on_remove = clear_server_state)]
pub struct HttpServer {
    pub addr: Option<SocketAddr>,
    listener: Option<std::net::TcpListener>,
    runtime: Option<Handle>,
    pub max_body_bytes: usize,
    pub max_connections: Option<usize>,
    pub request_timeout: Option<Duration>,
    pub header_read_timeout: Option<Duration>,
}

impl HttpServer {
    pub const DEFAULT_MAX_BODY_BYTES: usize = 1024 * 1024;
    pub const DEFAULT_MAX_CONNECTIONS: usize = 128;
    pub const DEFAULT_REQUEST_QUEUE_CAPACITY: usize = 256;
    pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
    pub const DEFAULT_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

    pub fn bind(addr: SocketAddr) -> Self {
        Self {
            addr: Some(addr),
            listener: None,
            runtime: None,
            max_body_bytes: Self::DEFAULT_MAX_BODY_BYTES,
            max_connections: Some(Self::DEFAULT_MAX_CONNECTIONS),
            request_timeout: Some(Self::DEFAULT_REQUEST_TIMEOUT),
            header_read_timeout: Some(Self::DEFAULT_HEADER_READ_TIMEOUT),
        }
    }

    pub fn from_listener(listener: std::net::TcpListener) -> Self {
        let addr = HttpHost::listener_local_addr(&listener);
        Self {
            addr,
            listener: Some(listener),
            runtime: None,
            max_body_bytes: Self::DEFAULT_MAX_BODY_BYTES,
            max_connections: Some(Self::DEFAULT_MAX_CONNECTIONS),
            request_timeout: Some(Self::DEFAULT_REQUEST_TIMEOUT),
            header_read_timeout: Some(Self::DEFAULT_HEADER_READ_TIMEOUT),
        }
    }

    pub fn with_runtime(mut self, runtime: Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub fn with_max_body_bytes(mut self, max_body_bytes: usize) -> Self {
        self.max_body_bytes = max_body_bytes;
        self
    }

    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = Some(max_connections.max(1));
        self
    }

    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }

    pub fn with_header_read_timeout(mut self, timeout: Duration) -> Self {
        self.header_read_timeout = Some(timeout);
        self
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HttpServerBound(pub SocketAddr);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HttpServerError(pub String);

impl HttpServerError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for HttpServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Component)]
struct ServerRuntime {
    accept_task: Option<TokioTask>,
    shutdown: watch::Sender<bool>,
    active_connections: Arc<AtomicUsize>,
    drain_waker: Arc<Mutex<Option<Waker>>>,
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
    }
}

fn clear_server_state(mut world: DeferredWorld, context: HookContext) {
    world.commands().entity(context.entity).try_remove::<(
        ServerRuntime,
        SpawnReceiver<IncomingRequest>,
        HttpServerBound,
        HttpServerError,
        ShutdownBarrier,
    )>();
}

type PendingServers<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut HttpServer),
    (Without<ServerRuntime>, Without<HttpServerError>),
>;

fn start_servers(
    mut pending: PendingServers,
    default_runtime: Option<Res<HttpRuntime>>,
    shared_runtime: Option<Res<TokioRuntime>>,
    wake: Option<Res<ChannelWake>>,
    shutdown: Option<Res<ShutdownState>>,
    mut commands: Commands,
) {
    if shutdown
        .is_some_and(|state| vmux_ecs::ShutdownStateOps(&state).phase() != ShutdownPhase::Running)
    {
        return;
    }
    for (entity, mut server) in &mut pending {
        let handle = if let Some(handle) = &server.runtime {
            Ok(handle.clone())
        } else if let Some(runtime) = default_runtime.as_deref() {
            Ok(runtime.0.clone())
        } else if let Some(runtime) = shared_runtime.as_deref() {
            Ok(runtime.handle.clone())
        } else {
            Handle::try_current()
                .map_err(|_| "no tokio runtime available for HTTP server".to_string())
        };
        let handle = match handle {
            Ok(handle) => handle,
            Err(message) => {
                commands
                    .entity(entity)
                    .insert(HttpServerError::new(message));
                continue;
            }
        };
        let (listener, local_addr) =
            match HttpHost::bind_listener(server.listener.take(), server.addr, &handle) {
                Ok(bound) => bound,
                Err(message) => {
                    commands
                        .entity(entity)
                        .insert(HttpServerError::new(message));
                    continue;
                }
            };
        let (sender, receiver) = vmux_channel::SpawnReceiverOps::<IncomingRequest>::bounded(
            HttpServer::DEFAULT_REQUEST_QUEUE_CAPACITY,
        );
        let drain_waker = Arc::new(Mutex::new(wake.as_ref().map(|wake| wake.0.clone())));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let connection_limit = server
            .max_connections
            .map(|limit| Arc::new(Semaphore::new(limit)));
        let config = AcceptConfig {
            server_entity: entity,
            sender,
            max_body_bytes: server.max_body_bytes,
            connection_limit,
            request_timeout: server.request_timeout,
            header_read_timeout: server.header_read_timeout,
            shutdown: shutdown_rx,
            active_connections: Arc::clone(&active_connections),
            drain_waker: Arc::clone(&drain_waker),
        };
        let accept_handle = handle.clone();
        let accept_task =
            TokioTask::spawn(&handle, config.run_accept_loop(listener, accept_handle));
        commands.entity(entity).insert((
            HttpServerBound(local_addr),
            receiver,
            ServerRuntime {
                accept_task: Some(accept_task),
                shutdown: shutdown_tx,
                active_connections,
                drain_waker,
            },
        ));
    }
}

fn reap_responded(requests: Query<(Entity, &HttpResponder)>, mut commands: Commands) {
    for (entity, responder) in &requests {
        if responder
            .tx
            .as_ref()
            .is_none_or(tokio::sync::oneshot::Sender::is_closed)
        {
            commands.entity(entity).try_despawn();
        }
    }
}

fn begin_shutdown(
    mut servers: Query<(
        Entity,
        &mut ServerRuntime,
        Option<&SpawnReceiver<IncomingRequest>>,
    )>,
    requests: Query<(&ChildOf, &HttpResponder), With<HttpRequest>>,
    wake: Option<Res<ChannelWake>>,
    mut commands: Commands,
) {
    for (entity, mut runtime, receiver) in &mut servers {
        if let Some(wake) = &wake
            && let Ok(mut guard) = runtime.drain_waker.lock()
        {
            *guard = Some(wake.0.clone());
        }
        let _ = runtime.shutdown.send(true);
        if let Some(task) = runtime.accept_task.take() {
            task.abort();
        }
        if let Some(receiver) = receiver {
            vmux_channel::SpawnReceiverOps(receiver).close();
        }
        commands.entity(entity).remove::<HttpServerBound>();
        let has_pending_requests = requests.iter().any(|(parent, responder)| {
            parent.parent() == entity
                && !responder
                    .tx
                    .as_ref()
                    .is_none_or(tokio::sync::oneshot::Sender::is_closed)
        });
        if has_pending_requests || runtime.active_connections.load(Ordering::Acquire) > 0 {
            commands.entity(entity).insert(ShutdownBarrier);
        }
    }
}

fn sync_shutdown_barriers(
    servers: Query<(Entity, &ServerRuntime), With<ShutdownBarrier>>,
    requests: Query<(&ChildOf, &HttpResponder), With<HttpRequest>>,
    mut commands: Commands,
) {
    for (entity, runtime) in &servers {
        let has_pending_requests = requests.iter().any(|(parent, responder)| {
            parent.parent() == entity
                && !responder
                    .tx
                    .as_ref()
                    .is_none_or(tokio::sync::oneshot::Sender::is_closed)
        });
        if !has_pending_requests && runtime.active_connections.load(Ordering::Acquire) == 0 {
            commands.entity(entity).remove::<ShutdownBarrier>();
        }
    }
}

fn finish_shutdown(
    requests: Query<Entity, With<HttpRequest>>,
    servers: Query<Entity, With<ServerRuntime>>,
    mut commands: Commands,
) {
    for entity in &requests {
        commands.entity(entity).try_despawn();
    }
    for entity in &servers {
        commands.entity(entity).try_remove::<(
            ServerRuntime,
            SpawnReceiver<IncomingRequest>,
            HttpServerBound,
            ShutdownBarrier,
        )>();
    }
}
