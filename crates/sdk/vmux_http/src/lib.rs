use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use driver::{AcceptConfig, ServerRuntime};
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
pub use message::{HttpRequest, HttpResponder, HttpResponse};
use tokio::net::TcpListener as TokioTcpListener;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use vmux_channel::{AsyncChannelPlugin, ChannelWake, SpawnReceiver};
use vmux_ecs::{
    Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPhase, ShutdownPlugin, ShutdownSet,
    ShutdownState,
};
use vmux_task::TokioTask;
pub use vmux_task::{TokioRuntime, TokioRuntimePlugin};
#[cfg(feature = "web")]
pub use web::{
    WebDocument, WebPagePlugin, WebPageSet, WebRequest, WebResponder, WebServer, WebServerConfig,
};

mod driver;
mod message;
#[cfg(test)]
mod tests;
#[cfg(feature = "web")]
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpServerSet {
    Accept,
    Serve,
    Reap,
}

#[derive(Resource, Clone, Debug)]
pub struct HttpRuntime(Handle);

impl HttpRuntime {
    pub fn new(handle: Handle) -> Self {
        Self(handle)
    }

    pub fn handle(&self) -> &Handle {
        &self.0
    }
}

#[derive(Component)]
#[component(on_remove = clear_server_state)]
pub struct HttpServer {
    addr: Option<SocketAddr>,
    listener: Option<std::net::TcpListener>,
    runtime: Option<Handle>,
    max_body_bytes: usize,
    max_connections: Option<usize>,
    request_timeout: Option<Duration>,
    header_read_timeout: Option<Duration>,
}

impl HttpServer {
    pub const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

    pub fn bind(addr: SocketAddr) -> Self {
        Self {
            addr: Some(addr),
            listener: None,
            runtime: None,
            max_body_bytes: Self::DEFAULT_MAX_BODY_BYTES,
            max_connections: None,
            request_timeout: None,
            header_read_timeout: None,
        }
    }

    pub fn from_listener(listener: std::net::TcpListener) -> Self {
        let addr = listener.local_addr().ok();
        Self {
            addr,
            listener: Some(listener),
            runtime: None,
            max_body_bytes: Self::DEFAULT_MAX_BODY_BYTES,
            max_connections: None,
            request_timeout: None,
            header_read_timeout: None,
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

    pub fn max_connections(&self) -> Option<usize> {
        self.max_connections
    }

    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }

    pub fn request_timeout(&self) -> Option<Duration> {
        self.request_timeout
    }

    pub fn with_header_read_timeout(mut self, timeout: Duration) -> Self {
        self.header_read_timeout = Some(timeout);
        self
    }

    pub fn header_read_timeout(&self) -> Option<Duration> {
        self.header_read_timeout
    }

    pub fn addr(&self) -> Option<SocketAddr> {
        self.addr
    }

    fn resolve_runtime(
        &self,
        http_runtime: Option<&HttpRuntime>,
        shared_runtime: Option<&TokioRuntime>,
    ) -> Result<Handle, String> {
        if let Some(handle) = &self.runtime {
            return Ok(handle.clone());
        }
        if let Some(runtime) = http_runtime {
            return Ok(runtime.handle().clone());
        }
        if let Some(runtime) = shared_runtime {
            return Ok(runtime.handle().clone());
        }
        Handle::try_current().map_err(|_| "no tokio runtime available for HTTP server".to_string())
    }

    fn take_listener(&mut self, handle: &Handle) -> Result<(TokioTcpListener, SocketAddr), String> {
        let std_listener = if let Some(listener) = self.listener.take() {
            listener
        } else if let Some(addr) = self.addr {
            std::net::TcpListener::bind(addr)
                .map_err(|error| format!("failed to bind {addr}: {error}"))?
        } else {
            return Err("HTTP server listener already consumed".to_string());
        };
        std_listener
            .set_nonblocking(true)
            .map_err(|error| format!("failed to set nonblocking listener: {error}"))?;
        let local_addr = std_listener
            .local_addr()
            .map_err(|error| format!("failed to read listener local address: {error}"))?;
        let _guard = handle.enter();
        let listener = TokioTcpListener::from_std(std_listener)
            .map_err(|error| format!("failed to register tokio TCP listener: {error}"))?;
        Ok((listener, local_addr))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HttpServerBound(SocketAddr);

impl HttpServerBound {
    pub const fn addr(&self) -> SocketAddr {
        self.0
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HttpServerError(String);

impl HttpServerError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HttpServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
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
    if shutdown.is_some_and(|state| state.phase() != ShutdownPhase::Running) {
        return;
    }
    for (entity, mut server) in &mut pending {
        let handle =
            match server.resolve_runtime(default_runtime.as_deref(), shared_runtime.as_deref()) {
                Ok(handle) => handle,
                Err(message) => {
                    commands
                        .entity(entity)
                        .insert(HttpServerError::new(message));
                    continue;
                }
            };
        let (listener, local_addr) = match server.take_listener(&handle) {
            Ok(bound) => bound,
            Err(message) => {
                commands
                    .entity(entity)
                    .insert(HttpServerError::new(message));
                continue;
            }
        };
        let (sender, receiver) = SpawnReceiver::<IncomingRequest>::unbounded();
        let drain_waker = Arc::new(Mutex::new(wake.as_ref().map(|wake| wake.0.clone())));
        if let Some(wake) = &wake {
            sender.bind_waker(wake.0.clone());
        }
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
        if responder.is_closed() {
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
        if let Some(wake) = &wake {
            runtime.bind_waker(&wake.0);
        }
        runtime.stop_accepting();
        if let Some(receiver) = receiver {
            receiver.close();
        }
        commands.entity(entity).remove::<HttpServerBound>();
        let has_pending_requests = requests
            .iter()
            .any(|(parent, responder)| parent.parent() == entity && !responder.is_closed());
        if has_pending_requests || runtime.active_connections() > 0 {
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
        let has_pending_requests = requests
            .iter()
            .any(|(parent, responder)| parent.parent() == entity && !responder.is_closed());
        if !has_pending_requests && runtime.active_connections() == 0 {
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
