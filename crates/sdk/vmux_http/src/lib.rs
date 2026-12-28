#[cfg(feature = "server")]
use std::fmt;
#[cfg(feature = "server")]
use std::mem;
#[cfg(feature = "server")]
use std::net::{SocketAddr, TcpListener};
#[cfg(feature = "server")]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "server")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "server")]
use std::task::Waker;
#[cfg(feature = "server")]
use std::time::Duration;

#[cfg(feature = "server")]
use bevy_app::{App, Plugin, PostUpdate, Update};
#[cfg(feature = "server")]
use bevy_ecs::lifecycle::HookContext;
#[cfg(feature = "server")]
use bevy_ecs::prelude::*;
#[cfg(feature = "server")]
use bevy_ecs::world::DeferredWorld;
#[cfg(feature = "server")]
pub use cache::{
    CacheEntryState, CacheInvalidationMode, CacheRevalidationRequested, CacheStoreResponse,
    CacheTags, CacheTtl, CachedResponse, InvalidateCacheTag, ResponseCacheKey, ResponseCachePlugin,
    ResponseCacheSet, ResponseEtag,
};
#[cfg(any(feature = "server", feature = "client"))]
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
#[cfg(feature = "server")]
pub use message::{
    HttpCall, HttpReplyChannel, HttpRequest, HttpResponder, HttpResponse, OutboundResponse,
};
#[cfg(feature = "server")]
pub use middleware::{
    CacheControlPolicy, CookieSameSite, CorsPolicy, CsrfPolicy, MiddlewarePlugin, MiddlewareSet,
    RateLimitBucket, RateLimitPolicy, RateLimitQuota, RouteScope, SessionCookieHeader,
    SessionCookiePolicy, SessionCookieValue,
};
pub use seo::{PageSeoMetadata, RobotsPolicy, RobotsTxt, SitemapEntry, SitemapXml};
#[cfg(feature = "server")]
pub use seo::{SeoPlugin, SeoSet};
#[cfg(feature = "server")]
use server::ServerLauncher;
#[cfg(feature = "server")]
pub use ssg::{
    AssetEntry, AssetInput, AssetManifest, AssetManifestLookup, HtmlDocumentInput, IslandHydration,
    IslandMarker, PrerenderCompleted, PrerenderHtml, PrerenderRequest, PrerenderRoute,
    PrerenderedDocument, RenderedIsland, SsgPlugin, SsgSet,
};
#[cfg(feature = "server")]
use tokio::runtime::Handle;
#[cfg(feature = "server")]
use tokio::sync::watch;
#[cfg(feature = "ui-bridge")]
pub use ui_bridge::{
    AllowedWebHost, WebSession, WebSessionConfig, WebSessionOutbox, WebSessionPlugin, WebSessionSet,
};
#[cfg(feature = "ui-bridge")]
pub use vmux_api as api;
#[cfg(feature = "server")]
use vmux_channel::{AsyncChannelPlugin, ChannelWake, SpawnReceiver};
#[cfg(feature = "server")]
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPlugin, ShutdownSet};
#[cfg(feature = "server")]
use vmux_task::TokioTask;
#[cfg(feature = "server")]
pub use vmux_task::{TokioRuntime, TokioRuntimePlugin};

#[cfg(feature = "server")]
pub mod cache;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "server")]
mod message;
#[cfg(feature = "server")]
pub mod middleware;
pub mod seo;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
pub mod ssg;
#[cfg(all(test, feature = "server"))]
mod tests;
#[cfg(feature = "ui-bridge")]
mod ui_bridge;

#[cfg(feature = "server")]
pub(crate) type IncomingRequest = (ChildOf, HttpCall, HttpResponder);

#[cfg(feature = "server")]
pub struct HttpServerPlugin;

#[cfg(feature = "server")]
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
                    (flush_outbound, reap_responded)
                        .chain()
                        .in_set(HttpServerSet::Reap),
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

#[cfg(feature = "server")]
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ServerInstalled;

#[cfg(feature = "server")]
#[vmux_ecs::system_set]
pub enum HttpServerSet {
    Accept,
    Serve,
    Reap,
}

#[cfg(feature = "server")]
#[derive(Resource, Clone, Debug)]
pub struct HttpRuntime(pub Handle);

#[cfg(feature = "server")]
impl HttpRuntime {
    pub fn new(handle: Handle) -> Self {
        Self(handle)
    }
}

#[cfg(feature = "server")]
#[derive(Component)]
#[component(on_remove = clear_server_state)]
pub struct HttpServer {
    pub addr: Option<SocketAddr>,
    pub(crate) listener: Option<TcpListener>,
    pub(crate) runtime: Option<Handle>,
    pub max_body_bytes: usize,
    pub max_connections: Option<usize>,
    pub request_timeout: Option<Duration>,
    pub header_read_timeout: Option<Duration>,
}

#[cfg(feature = "server")]
impl From<TcpListener> for HttpServer {
    fn from(listener: TcpListener) -> Self {
        let addr = listener.local_addr().ok();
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
}

#[cfg(feature = "server")]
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

    pub fn from_listener(listener: TcpListener) -> Self {
        Self::from(listener)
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

#[cfg(feature = "server")]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HttpServerBound(pub SocketAddr);

#[cfg(feature = "server")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HttpServerError(pub String);

#[cfg(feature = "server")]
impl HttpServerError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[cfg(feature = "server")]
impl fmt::Display for HttpServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(feature = "server")]
#[derive(Component)]
pub(crate) struct ServerRuntime {
    pub(crate) accept_task: Option<TokioTask>,
    pub(crate) shutdown: watch::Sender<bool>,
    pub(crate) active_connections: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
}

#[cfg(feature = "server")]
impl Drop for ServerRuntime {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
    }
}

#[cfg(feature = "server")]
fn clear_server_state(mut world: DeferredWorld, context: HookContext) {
    world.commands().entity(context.entity).try_remove::<(
        ServerRuntime,
        SpawnReceiver<IncomingRequest>,
        HttpServerBound,
        HttpServerError,
        ShutdownBarrier,
    )>();
}

#[cfg(feature = "server")]
fn start_servers(
    mut pending: Populated<
        (Entity, &mut HttpServer),
        (Without<ServerRuntime>, Without<HttpServerError>),
    >,
    mut launcher: ServerLauncher,
) {
    if launcher.is_draining() {
        return;
    }
    for (entity, mut server) in &mut pending {
        launcher.launch(entity, &mut server);
    }
}

#[cfg(feature = "server")]
fn flush_outbound(
    mut responses: Populated<(Entity, &mut OutboundResponse, &mut HttpResponder)>,
    mut commands: Commands,
) {
    for (entity, mut outbound, mut responder) in &mut responses {
        if let Some(tx) = responder.tx.take() {
            let response = mem::replace(&mut outbound.0, HttpResponse::new(StatusCode::OK));
            let _ = tx.send(response);
        }
        commands.entity(entity).remove::<OutboundResponse>();
    }
}

#[cfg(feature = "server")]
fn reap_responded(requests: Populated<(Entity, &HttpResponder)>, mut commands: Commands) {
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

#[cfg(feature = "server")]
fn begin_shutdown(
    mut servers: Query<(
        Entity,
        &mut ServerRuntime,
        Option<&SpawnReceiver<IncomingRequest>>,
    )>,
    requests: Query<(&ChildOf, &HttpResponder), With<HttpCall>>,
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
            receiver.close();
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

#[cfg(feature = "server")]
fn sync_shutdown_barriers(
    servers: Populated<(Entity, &ServerRuntime), With<ShutdownBarrier>>,
    requests: Query<(&ChildOf, &HttpResponder), With<HttpCall>>,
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

#[cfg(feature = "server")]
fn finish_shutdown(
    requests: Query<Entity, With<HttpCall>>,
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
