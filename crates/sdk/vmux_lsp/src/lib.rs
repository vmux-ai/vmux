use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_ecs::world::DeferredWorld;
use diagnostics::Ticket;
use serde_json::Value;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{
    OperationBundle, OperationCompleted, OperationState, OperationTarget, OperationTargetRevision,
};

pub use diagnostics::{
    DiagnosticPath, Diagnostics, DiagnosticsInbox, DiagnosticsSender, ReceivedDiagnostics,
};
pub use document::{ChangeDocument, CloseDocument, DocumentApplied, DocumentFailure, OpenDocument};
pub use server::{
    LaunchServer, RestartServer, ServerCompleted, ServerFailure, StartServer, StopServer, Stopped,
};
pub use transport::{Capabilities, PendingReplies, Transport, TransportHandle, WireReply};

mod diagnostics;
mod document;
mod server;
#[cfg(test)]
mod tests;
mod transport;

struct RequestTimeout;

#[derive(Component)]
struct RequestExpired;

pub struct LspPlugin;

impl Plugin for LspPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<RequestTimeout>::default(),
            server::ServersPlugin,
            document::DocumentsPlugin,
            diagnostics::DiagnosticsPlugin,
        ))
        .init_resource::<RequestPolicy>()
        .add_observer(on_request_timeout)
        .configure_sets(
            Update,
            (
                Set::Servers,
                Set::Documents,
                Set::Diagnostics,
                Set::Requests,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (arm_deadlines, cancel, collect)
                .chain()
                .in_set(Set::Requests),
        );
    }
}

#[vmux_ecs::system_set]
pub enum Set {
    Servers,
    Documents,
    Requests,
    Diagnostics,
}

#[derive(Component)]
pub struct Root;

#[derive(Component)]
pub struct Server;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
#[component(immutable)]
pub struct ServerKey {
    pub root: PathBuf,
    pub command: String,
    pub arguments: Vec<String>,
}

impl ServerKey {
    pub fn new(root: impl Into<PathBuf>, command: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            command: command.into(),
            arguments: Vec::new(),
        }
    }

    pub fn with_arguments(mut self, arguments: Vec<String>) -> Self {
        self.arguments = arguments;
        self
    }
}

#[derive(Component)]
#[require(DocumentConnection)]
#[component(on_add = bind)]
pub struct Document {
    pub version: i32,
}

#[derive(Component, Default)]
struct DocumentConnection(Option<uuid::Uuid>);

fn bind(mut world: DeferredWorld, context: HookContext) {
    let identity = world
        .get::<ChildOf>(context.entity)
        .and_then(|parent| world.get::<Transport>(parent.parent()))
        .map(|transport| transport.identity);
    if let Some(mut connection) = world.get_mut::<DocumentConnection>(context.entity) {
        connection.0 = identity;
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DocumentPath(pub PathBuf);

pub struct DocumentUri<'a>(pub &'a Path);

impl From<DocumentUri<'_>> for Option<String> {
    fn from(value: DocumentUri<'_>) -> Self {
        url::Url::from_file_path(value.0).ok().map(String::from)
    }
}

#[derive(Component, Clone, Copy)]
#[require(BindingGeneration)]
#[component(on_insert = renew)]
#[relationship(relationship_target = DocumentViews)]
pub struct DocumentBinding(pub Entity);

impl DocumentBinding {
    pub const fn new(document: Entity) -> Self {
        Self(document)
    }
}

#[derive(Component)]
#[relationship_target(relationship = DocumentBinding)]
pub struct DocumentViews(Vec<Entity>);

#[derive(Component)]
struct BindingGeneration(uuid::Uuid);

impl Default for BindingGeneration {
    fn default() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

fn renew(mut world: DeferredWorld, context: HookContext) {
    if let Some(mut generation) = world.get_mut::<BindingGeneration>(context.entity) {
        generation.0 = uuid::Uuid::new_v4();
    }
}

#[derive(Component, Clone, Copy)]
#[relationship(relationship_target = ServerUsers)]
pub struct ServerBinding(pub Entity);

impl ServerBinding {
    pub const fn new(server: Entity) -> Self {
        Self(server)
    }
}

#[derive(Component)]
#[relationship_target(relationship = ServerBinding)]
pub struct ServerUsers(Vec<Entity>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub document: Entity,
    pub server: Entity,
    pub version: i32,
    pub transport: uuid::Uuid,
    pub binding: uuid::Uuid,
}

#[derive(SystemParam)]
pub struct Lookup<'w, 's> {
    servers: Query<'w, 's, (Entity, &'static ServerKey), With<Server>>,
    transports: Query<'w, 's, &'static Transport>,
    documents: Query<
        'w,
        's,
        (
            Entity,
            &'static DocumentPath,
            &'static Document,
            &'static ChildOf,
            &'static DocumentConnection,
        ),
        Without<document::Closed>,
    >,
    bindings: Query<'w, 's, (&'static DocumentBinding, &'static BindingGeneration)>,
    diagnostics: Query<'w, 's, &'static Diagnostics>,
    diagnostic_tickets: Query<'w, 's, &'static Ticket>,
    diagnostic_paths: Query<'w, 's, &'static DiagnosticPath>,
}

impl Lookup<'_, '_> {
    pub fn stamp_current(&self, owner: Entity, stamp: &Stamp) -> bool {
        let Ok((binding, generation)) = self.bindings.get(owner) else {
            return false;
        };
        let Ok((_, _, document, parent, connection)) = self.documents.get(stamp.document) else {
            return false;
        };
        binding.0 == stamp.document
            && generation.0 == stamp.binding
            && document.version == stamp.version
            && parent.parent() == stamp.server
            && connection.0 == Some(stamp.transport)
            && self
                .transports
                .get(stamp.server)
                .is_ok_and(|transport| transport.identity == stamp.transport)
            && self.servers.contains(stamp.server)
    }

    pub fn server_current(&self, server: Entity) -> bool {
        self.servers.contains(server) && self.transports.contains(server)
    }

    pub fn diagnostics(&self, owner: Entity) -> Option<&Diagnostics> {
        let (binding, _) = self.bindings.get(owner).ok()?;
        let ticket = self.diagnostic_tickets.get(binding.0).ok()?;
        if !self.ticket_current(ticket) {
            return None;
        }
        self.diagnostics.get(binding.0).ok()
    }

    pub fn server(&self, key: &ServerKey) -> Option<Entity> {
        let mut found = None;
        for (entity, candidate) in &self.servers {
            if candidate != key {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(entity);
        }
        found
    }

    pub fn document(&self, owner: Entity, path: &Path) -> Option<Stamp> {
        let (binding, generation) = self.bindings.get(owner).ok()?;
        let entity = binding.0;
        let (_, candidate, document, parent, connection) = self.documents.get(entity).ok()?;
        if candidate.0 != path || !self.server_current(parent.parent()) {
            return None;
        }
        let identity = self.transport(parent.parent())?.identity;
        if connection.0 != Some(identity) {
            return None;
        }
        Some(Stamp {
            document: entity,
            server: parent.parent(),
            version: document.version,
            transport: identity,
            binding: generation.0,
        })
    }

    pub fn key(&self, server: Entity) -> Option<&ServerKey> {
        Some(self.servers.get(server).ok()?.1)
    }

    pub fn key_for(&self, owner: Entity, path: &Path) -> Option<&ServerKey> {
        self.key(self.document(owner, path)?.server)
    }

    pub fn transport(&self, server: Entity) -> Option<&Transport> {
        self.transports.get(server).ok()
    }

    pub fn transport_current(&self, server: Entity, identity: uuid::Uuid) -> bool {
        self.server_current(server)
            && self
                .transport(server)
                .is_some_and(|transport| transport.identity == identity)
    }

    pub fn request(
        &self,
        owner: Entity,
        path: &Path,
        method: &str,
        params: Value,
    ) -> Option<Request> {
        let stamp = self.document(owner, path)?;
        let transport = self.transport(stamp.server)?.clone();
        transport.provides(method).then(|| {
            let wire = transport.request(method, params);
            Request::new(owner, stamp, transport, wire)
        })
    }
}

struct RequestCancelGuard {
    transport: Transport,
    id: i64,
    finished: bool,
}

impl Drop for RequestCancelGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.transport.cancel(self.id);
            self.finished = true;
        }
    }
}

#[derive(Component)]
pub struct Request {
    owner: Entity,
    stamp: Stamp,
    cancel: RequestCancelGuard,
    wire: WireReply,
}

#[derive(Component)]
struct RequestOwner(Entity);

#[derive(Resource)]
pub struct RequestPolicy {
    pub timeout: Duration,
}

impl Default for RequestPolicy {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
        }
    }
}

impl Request {
    fn new(owner: Entity, stamp: Stamp, transport: Transport, wire: WireReply) -> Self {
        let id = wire.id;
        Self {
            owner,
            stamp,
            cancel: RequestCancelGuard {
                transport,
                id,
                finished: false,
            },
            wire,
        }
    }

    pub fn bundle(self) -> impl Bundle {
        (
            OperationBundle::named("lsp.request"),
            OperationTarget::new(self.stamp.document),
            OperationTargetRevision(self.stamp.version as u64),
            self.stamp,
            RequestOwner(self.owner),
            self,
        )
    }
}

#[derive(Component)]
pub struct Response(pub Value);

fn arm_deadlines(
    clock: Option<Res<Clock>>,
    policy: Res<RequestPolicy>,
    requests: Query<Entity, (Added<Request>, Without<Deadline<RequestTimeout>>)>,
    mut commands: Commands,
) {
    let Some(clock) = clock.as_deref() else {
        return;
    };
    for entity in &requests {
        commands
            .entity(entity)
            .insert(Deadline::<RequestTimeout>::after(clock, policy.timeout));
    }
}

fn on_request_timeout(trigger: On<DeadlineReached<RequestTimeout>>, mut commands: Commands) {
    commands.entity(trigger.entity).try_insert(RequestExpired);
}

#[allow(clippy::type_complexity)]
fn cancel(
    lookup: Lookup,
    clock: Option<Res<Clock>>,
    mut requests: Query<(
        Entity,
        &mut Request,
        &OperationState,
        Has<RequestExpired>,
        Option<&Deadline<RequestTimeout>>,
    )>,
    responses: Query<(Entity, &Stamp, &RequestOwner), With<Response>>,
    mut commands: Commands,
) {
    for (entity, mut request, state, expired_marker, deadline) in &mut requests {
        let current = lookup.stamp_current(request.owner, &request.stamp);
        let expired = expired_marker
            || clock
                .as_deref()
                .zip(deadline)
                .is_some_and(|(clock, deadline)| clock.now() >= deadline.at);
        let active = matches!(state, OperationState::Pending | OperationState::Running);
        if current && !expired && active {
            continue;
        }
        if !request.cancel.finished {
            request.cancel.transport.cancel(request.cancel.id);
            request.cancel.finished = true;
        }
        if active {
            if current && expired {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err("language server request timed out".into()),
                });
            } else {
                commands.entity(entity).insert(OperationState::Canceled);
            }
        }
        commands
            .entity(entity)
            .remove::<(Request, Deadline<RequestTimeout>, RequestExpired)>();
    }
    for (entity, stamp, owner) in &responses {
        if !lookup.stamp_current(owner.0, stamp) {
            commands.entity(entity).remove::<Response>();
        }
    }
}

fn collect(mut requests: Query<(Entity, &mut Request)>, mut commands: Commands) {
    for (entity, mut request) in &mut requests {
        let response = match request.wire.receiver.try_recv() {
            Ok(response) => response,
            Err(crossbeam_channel::TryRecvError::Empty) => continue,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                if !request.cancel.finished {
                    request.cancel.transport.cancel(request.cancel.id);
                    request.cancel.finished = true;
                }
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err("language server response channel closed".into()),
                });
                commands
                    .entity(entity)
                    .remove::<(Request, Deadline<RequestTimeout>, RequestExpired)>();
                continue;
            }
        };
        request.cancel.finished = true;
        let result = match response.get("error").filter(|error| !error.is_null()) {
            Some(error) => Err(error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("language server rejected the request")
                .to_string()),
            None => Ok(()),
        };
        if result.is_ok() {
            commands.entity(entity).insert(Response(response));
        }
        commands.trigger(OperationCompleted { entity, result });
        commands
            .entity(entity)
            .remove::<(Request, Deadline<RequestTimeout>, RequestExpired)>();
    }
}
