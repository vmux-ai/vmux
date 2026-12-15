use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use bevy::app::{App, Plugin};
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_api::mcp::{
    McpAuthorization, McpLinkOpenRequest, McpServerCancelRequest, McpServerEntry,
    McpServerOperation, McpServerRequest, McpServerResult, McpServersRequest, McpServersUiState,
};
use vmux_ecs::{
    EntityTarget, Operation, OperationCompleted, OperationPlugin, OperationRetained,
    OperationTarget, PageOpenRequest, UiEvent, UiIpcEventPlugin, UiPageReady, UiStatePlugin,
};

use crate::mcp_config::{
    McpAuthSpec, McpConfigScope, McpResolvedServer, McpServerOverride, McpServerSpec,
};

mod auth;
mod links;
mod publish;
mod remove;
mod snapshot;

pub struct McpConnectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionSet;

#[derive(Event)]
pub struct ConnectorConnectionCompleted(pub McpServerResult);

impl Plugin for McpConnectionPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.add_plugins(vmux_runner::WinitWakePlugin);
        if !app.is_plugin_added::<crate::McpRegistryPlugin>() {
            app.add_plugins(crate::McpRegistryPlugin);
        }
        app.add_plugins((
            auth::AuthPlugin,
            links::LinksPlugin,
            publish::PublishPlugin,
            remove::RemovePlugin,
            snapshot::SnapshotPlugin,
        ))
        .init_resource::<McpObservationVersion>()
        .add_plugins((
            UiIpcEventPlugin::<(
                McpServersRequest,
                McpServerRequest,
                McpServerCancelRequest,
                McpLinkOpenRequest,
            )>::default(),
            UiStatePlugin::<McpServersUiState>::default(),
        ))
        .add_message::<PageOpenRequest>()
        .add_message::<vmux_ecs::browser::BrowserOpenRequest>()
        .add_observer(request_mcp_connections)
        .add_observer(begin_mcp_snapshot)
        .add_observer(request_mcp_server)
        .add_observer(cancel)
        .add_observer(page_ready)
        .add_observer(dispose_setup)
        .add_systems(
            Update,
            retire_sources
                .after(auth::AuthSet)
                .after(remove::RemoveSet)
                .before(snapshot::SnapshotSet),
        );
    }
}

#[derive(Component, Clone, Default)]
pub(super) struct Cancellation(pub(super) Arc<AtomicBool>);

#[derive(Component)]
struct OperationCancelGuard(Arc<AtomicBool>);

impl Drop for OperationCancelGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn cancel(
    trigger: On<UiEvent<McpServerCancelRequest>>,
    bindings: Query<&EntityTarget<McpConnectionOperation>>,
    operations: Query<(
        Option<&Cancellation>,
        Option<&PendingMcpOperation>,
        Option<&auth::Source>,
    )>,
    mut states: Query<&mut McpPageState>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    if let Ok(binding) = bindings.get(target) {
        let entity = vmux_ecs::EntityTargetOps(*binding).entity();
        if let Ok((cancellation, pending, source)) = operations.get(entity) {
            if let Some(cancellation) = cancellation {
                cancellation.0.store(true, Ordering::Release);
            }
            let info = pending
                .map(|pending| (pending.id.clone(), pending.disconnect))
                .or_else(|| source.map(|source| (source.id.clone(), source.disconnect)));
            if let Some((id, disconnect)) = info {
                if pending.is_some() {
                    commands
                        .entity(entity)
                        .remove::<PendingMcpOperation>()
                        .insert(McpCompletion {
                            id: id.clone(),
                            disconnect,
                            success: false,
                            message: "Authentication cancelled".into(),
                        });
                    commands.trigger(OperationCompleted {
                        entity,
                        result: Err("Authentication cancelled".into()),
                    });
                }
                commands.trigger(ConnectorConnectionCompleted(McpServerResult {
                    id,
                    operation: if disconnect {
                        McpServerOperation::Disconnect
                    } else {
                        McpServerOperation::Connect
                    },
                    success: false,
                    message: String::new(),
                }));
            }
        }
        commands
            .entity(target)
            .remove::<EntityTarget<McpConnectionOperation>>();
    }
    if let Ok(mut state) = states.get_mut(target) {
        state.generation = state.generation.wrapping_add(1).max(1);
        state.pending = false;
        state.loading = false;
        state.authorization = None;
    }
    commands.entity(target).remove::<McpCompletion>();
    commands.trigger(McpSnapshotRequest { target });
}

#[derive(Component)]
struct SetupOwner(vmux_api::mcp::ConnectorSetupRoute);

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<&vmux_ecs::PageMetadata>,
    owners: Query<&SetupOwner>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok(page) = pages.get(target) else {
        return;
    };
    let setup = vmux_api::mcp::ConnectorSetupRoute::parse(&page.url);
    if owners
        .get(target)
        .is_ok_and(|owner| Some(&owner.0) != setup.as_ref())
    {
        if let Ok(owner) = owners.get(target) {
            commands.trigger(ConnectorConnectionCompleted(McpServerResult {
                id: owner.0.0.clone(),
                operation: McpServerOperation::Connect,
                success: false,
                message: String::new(),
            }));
        }
        commands.trigger(UiEvent {
            page: target,
            payload: McpServerCancelRequest,
        });
        commands.entity(target).remove::<SetupOwner>();
    }
    if let Some(setup) = setup {
        commands.entity(target).insert(SetupOwner(setup));
    }
    if vmux_api::RoutePattern::new(crate::CONNECTORS_URL, true).matches(&page.url) {
        commands.trigger(McpSnapshotRequest { target });
    }
}

fn dispose_setup(
    trigger: On<Despawn<SetupOwner>>,
    owners: Query<&SetupOwner>,
    bindings: Query<&EntityTarget<McpConnectionOperation>>,
    cancellations: Query<&Cancellation>,
    mut commands: Commands,
) {
    if let Ok(binding) = bindings.get(trigger.entity)
        && let Ok(cancellation) = cancellations.get(vmux_ecs::EntityTargetOps(*binding).entity())
    {
        cancellation.0.store(true, Ordering::Release);
    }
    if let Ok(owner) = owners.get(trigger.entity) {
        commands.trigger(ConnectorConnectionCompleted(McpServerResult {
            id: owner.0.0.clone(),
            operation: McpServerOperation::Connect,
            success: false,
            message: String::new(),
        }));
    }
}

fn request_mcp_connections(
    trigger: On<UiEvent<McpServersRequest>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    if !browsers
        .as_deref()
        .is_some_and(|browsers| browsers.can_emit_to(&target))
    {
        return;
    }
    commands.trigger(McpSnapshotRequest { target });
}

fn begin_mcp_snapshot(
    trigger: On<McpSnapshotRequest>,
    mut states: Query<&mut McpPageState>,
    mut commands: Commands,
) {
    let target = trigger.event().target;
    let generation = match states.get_mut(target) {
        Ok(mut state) => {
            if state.loading || state.pending {
                return;
            }
            state.generation = state.generation.wrapping_add(1).max(1);
            state.loading = true;
            commands.entity(target).remove::<McpCompletion>();
            state.generation
        }
        Err(_) => {
            let state = McpPageState {
                generation: 1,
                loading: true,
                ..Default::default()
            };
            let generation = state.generation;
            commands.entity(target).insert(state);
            generation
        }
    };
    commands.entity(target).insert(PendingMcpSnapshot {
        generation,
        result: None,
    });
}

fn request_mcp_server(
    trigger: On<UiEvent<McpServerRequest>>,
    mut states: Query<&mut McpPageState>,
    mut servers: Query<(
        Entity,
        &McpCatalogServer,
        &McpServerFacts,
        &mut McpServerClaim,
    )>,
    version: Res<McpObservationVersion>,
    credentials: Query<(Entity, Ref<vmux_ecs::profile::McpCredentials>)>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    let id = &trigger.event().payload.id;
    let Ok(mut state) = states.get_mut(target) else {
        return;
    };
    if state.loading
        || state.pending
        || !version.valid
        || version.owner.is_none()
        || state.owner != version.owner
        || !credentials.single().is_ok_and(|(owner, source)| {
            Some(owner) == version.owner && Some(source.last_changed()) == version.source_tick
        })
    {
        return;
    }
    let mut selected = None;
    for (entity, server, facts, claim) in &mut servers {
        if &server.id == id && claim.operation.is_none() {
            selected = Some((entity, facts, claim));
            break;
        }
    }
    let Some((server_entity, server, mut claim)) = selected else {
        return;
    };
    if !server.readable || server.occupied && !server.owned {
        return;
    }
    let disconnect = server.owned && server.authenticated;
    state.generation = state.generation.wrapping_add(1).max(1);
    state.pending = true;
    state.authorization = None;
    let cancellation = Cancellation::default();
    let operation = commands
        .spawn((
            Operation::bundle(if disconnect {
                "mcp.disconnect"
            } else {
                "mcp.connect"
            })
            .unwrap()
            .running(),
            OperationRetained,
            OperationTarget::new(target),
            EntityTarget::<McpCatalogServer>::new(server_entity),
            McpConnectionOperation,
            OperationCancelGuard(Arc::clone(&cancellation.0)),
            cancellation,
            PendingMcpOperation {
                generation: state.generation,
                owner: version.owner.unwrap(),
                id: id.clone(),
                disconnect,
            },
        ))
        .id();
    commands
        .entity(target)
        .remove::<McpCompletion>()
        .insert(EntityTarget::<McpConnectionOperation>::new(operation));
    claim.operation = Some(operation);
}

fn retire_sources(
    operations: Query<
        (
            Entity,
            &Cancellation,
            Option<&OperationTarget>,
            Option<&PendingMcpOperation>,
            Option<&auth::Source>,
        ),
        With<McpConnectionOperation>,
    >,
    states: Query<(&McpPageState, Option<&EntityTarget<McpConnectionOperation>>)>,
) {
    for (entity, cancellation, target, pending, source) in &operations {
        let Some(target) = target else {
            continue;
        };
        let generation = pending
            .map(|pending| pending.generation)
            .or_else(|| source.map(|source| source.generation));
        let active = states.get(target.entity()).is_ok_and(|(state, binding)| {
            generation.is_none_or(|generation| state.generation == generation)
                && binding
                    .is_some_and(|binding| vmux_ecs::EntityTargetOps(*binding).entity() == entity)
        });
        if !active {
            cancellation.0.store(true, Ordering::Release);
        }
    }
}

#[derive(EntityEvent)]
pub(crate) struct McpServersSnapshot {
    #[event_target]
    pub target: Entity,
    pub loading: bool,
    pub has_pending: bool,
    pub servers: Vec<McpServerEntry>,
}

#[derive(EntityEvent)]
pub(crate) struct McpSnapshotRequest {
    #[event_target]
    pub target: Entity,
}

#[derive(Component, Default)]
pub(super) struct McpPageState {
    pub(super) generation: u64,
    pub(super) owner: Option<Entity>,
    pub(super) loaded: bool,
    pub(super) loading: bool,
    pub(super) pending: bool,
    pub(super) authorization: Option<McpAuthorization>,
}

#[derive(Component, Default)]
pub(super) struct McpServerClaim {
    pub(super) operation: Option<Entity>,
}

#[derive(Component, Clone, Default)]
pub(super) struct McpServerFacts {
    pub(super) occupied: bool,
    pub(super) owned: bool,
    pub(super) authenticated: bool,
    pub(super) readable: bool,
    pub(super) account: Option<String>,
}

#[derive(Component)]
pub(super) struct McpConfiguredServer {
    pub(super) id: String,
    pub(super) description: String,
}

#[derive(Resource, Default)]
pub(super) struct McpObservationVersion {
    pub(super) next: u64,
    pub(super) current: u64,
    pub(super) owner: Option<Entity>,
    pub(super) valid: bool,
    pub(super) source_tick: Option<bevy::ecs::change_detection::Tick>,
}

#[derive(Component, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct McpCompletion {
    pub(super) id: String,
    pub(super) disconnect: bool,
    pub(super) success: bool,
    pub(super) message: String,
}

#[derive(Component)]
pub(super) struct McpAuthorizationUrl {
    pub(super) generation: u64,
    pub(super) authorization: McpAuthorization,
}

#[derive(Component)]
pub(super) struct McpConnectionOperation;

#[derive(Component)]
pub(super) struct PendingMcpOperation {
    pub(super) generation: u64,
    pub(super) owner: Entity,
    pub(super) id: String,
    pub(super) disconnect: bool,
}

#[derive(Component, Clone)]
pub(super) struct PendingMcpSnapshot {
    pub(super) generation: u64,
    pub(super) result: Option<McpCompletion>,
}

#[derive(Component, Clone, Default)]
pub(super) struct McpCatalogServer {
    pub(super) setup_url: Option<String>,
    pub(super) client_id: Option<String>,
    pub(super) client_id_env: Option<String>,
    pub(super) account_endpoint: Option<String>,
    pub(super) id: String,
    pub(super) url: String,
    pub(super) scopes: Vec<String>,
}

pub(crate) struct McpCatalogServerOps<'a>(pub(crate) &'a McpCatalogServer);

impl McpCatalogServerOps<'_> {
    pub(crate) fn spec(&self) -> McpServerSpec {
        McpServerSpec::Http {
            url: self.0.url.clone(),
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: McpAuthSpec::OAuth {
                scopes: self.0.scopes.clone(),
            },
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::McpDisclosure::Compact,
        }
    }

    pub(crate) fn device_client_id(&self) -> Option<String> {
        self.0
            .client_id_env
            .as_deref()
            .and_then(|key| std::env::var(key).ok())
            .or_else(|| self.0.client_id.clone())
            .filter(|id| !id.trim().is_empty())
    }

    pub(crate) fn authorizes(&self, resource: &str) -> bool {
        let Ok(stored) = url::Url::parse(resource) else {
            return false;
        };
        let Ok(requested) = url::Url::parse(&self.0.url) else {
            return false;
        };
        stored.scheme() == "https" && requested.scheme() == "https" && stored == requested
    }

    pub(crate) fn owns_spec(&self, spec: &McpServerSpec) -> bool {
        let McpServerSpec::Http {
            url,
            headers,
            header_env,
            bearer_token_env_var: None,
            auth,
            enabled: true,
            agents,
            disclosure: crate::McpDisclosure::Compact,
        } = spec
        else {
            return false;
        };
        url == &self.0.url
            && headers.is_empty()
            && header_env.is_empty()
            && agents.is_empty()
            && (matches!(auth, McpAuthSpec::None)
                || matches!(auth, McpAuthSpec::OAuth { scopes } if scopes == &self.0.scopes))
    }

    pub(crate) fn owns_override(&self, entry: &McpServerOverride) -> bool {
        matches!(entry, McpServerOverride::Define(spec) if self.owns_spec(spec))
    }

    pub(crate) fn owns_resolved(&self, server: &McpResolvedServer) -> bool {
        server.source == McpConfigScope::Global && self.owns_spec(&server.spec)
    }
}

#[cfg(test)]
mod tests;
