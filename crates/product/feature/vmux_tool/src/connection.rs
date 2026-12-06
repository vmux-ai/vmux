use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use bevy::app::{App, Plugin};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy_cef::prelude::{Browsers, UiEventPlugin, UiInput};
use snapshot::SnapshotContext;
use vmux_api::mcp::{
    McpAuthorization, McpLinkOpenRequest, McpServerCancelRequest, McpServerEntry,
    McpServerOperation, McpServerPending, McpServerRequest, McpServerResult, McpServerStatus,
    McpServersRequest, McpServersUiState,
};
use vmux_ecs::{
    EntityTarget, Operation, OperationCompleted, OperationPlugin, OperationRetained,
    OperationTarget, PageOpenRequest, PageOpenTarget, UiStatePlugin, UiStateWrite,
};
use vmux_feature::manifest::FeatureManifest;

use crate::driver::oauth::OauthTransport;
use crate::{McpServerManifest, McpTransport};

mod auth;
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
        if !app.is_plugin_added::<crate::storage::StoragePlugin>() {
            app.add_plugins(crate::storage::StoragePlugin);
        }
        app.add_plugins((
            auth::AuthPlugin,
            remove::RemovePlugin,
            snapshot::SnapshotPlugin,
        ))
        .init_resource::<McpObservationVersion>()
        .add_plugins((
            UiEventPlugin::<(
                McpServersRequest,
                McpServerRequest,
                McpServerCancelRequest,
                McpLinkOpenRequest,
            )>::default(),
            UiStatePlugin::<McpServersUiState>::default(),
        ))
        .add_message::<PageOpenRequest>()
        .add_message::<vmux_ecs::browser::BrowserOpenRequest>()
        .add_systems(Startup, spawn_mcp_catalog)
        .add_observer(request_mcp_connections)
        .add_observer(begin_mcp_snapshot)
        .add_observer(request_mcp_server)
        .add_observer(cancel)
        .add_observer(open_link)
        .add_observer(page_ready)
        .add_observer(dispose_setup)
        .add_systems(
            Update,
            (
                retire_sources,
                publish_mcp_authorization,
                retire_mcp_operations,
            )
                .chain()
                .after(auth::AuthSet)
                .after(remove::RemoveSet)
                .before(snapshot::SnapshotSet),
        )
        .add_systems(
            Update,
            (publish_mcp_connections, start_links, finish_links)
                .chain()
                .after(snapshot::SnapshotSet)
                .in_set(ConnectionSet),
        );
    }
}

#[derive(Component)]
struct ExternalLink(String);

#[derive(Component)]
struct ExternalLinkTask(Task<Result<(), String>>);

struct SystemBrowser;

impl SystemBrowser {
    fn open(url: &str) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(not(target_os = "macos"))]
        let program = "xdg-open";
        let status = std::process::Command::new(program)
            .arg(url)
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("System browser failed ({status})"));
        }
        Ok(())
    }
}

fn open_link(
    trigger: On<UiInput<McpLinkOpenRequest>>,
    states: Query<&McpPageState>,
    catalog: Query<&McpCatalogServer>,
    mut opens: MessageWriter<PageOpenRequest>,
    mut browsers: MessageWriter<vmux_ecs::browser::BrowserOpenRequest>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let url = &event.payload.url;
    if OauthTransport::https_url(url, "connector link").is_err() {
        return;
    }
    let sign_in = states.get(event.webview).is_ok_and(|state| {
        state
            .authorization
            .as_ref()
            .is_some_and(|authorization| &authorization.url == url)
    });
    let setup = catalog
        .iter()
        .any(|server| server.setup_url.as_ref() == Some(url));
    if !sign_in && !setup {
        return;
    }
    if event.payload.external {
        commands.spawn((
            Name::new("Open connector link externally"),
            ExternalLink(url.clone()),
            ChildOf(event.webview),
        ));
    } else if sign_in {
        browsers.write(vmux_ecs::browser::BrowserOpenRequest {
            source: event.webview,
            url: url.clone(),
        });
    } else {
        opens.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: url.clone(),
            request_id: None,
        });
    }
}

fn start_links(
    requests: Query<(Entity, &ExternalLink), Without<ExternalLinkTask>>,
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    for (entity, link) in &requests {
        let url = link.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        commands
            .entity(entity)
            .insert(ExternalLinkTask(IoTaskPool::get().spawn(async move {
                let result = SystemBrowser::open(&url);
                if let Some(wake) = wake {
                    let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
                }
                result
            })));
    }
}

fn finish_links(mut tasks: Query<(Entity, &mut ExternalLinkTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        if let Err(error) = result {
            warn!("Failed to open external connector link: {error}");
        }
        commands.entity(entity).despawn();
    }
}

#[derive(Component, Clone, Default)]
pub(super) struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub(super) fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.0.load(Ordering::Acquire) {
            return Err("Authentication cancelled".to_string());
        }
        Ok(())
    }

    pub(super) fn wait(&self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            self.check()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }
}

#[derive(Component)]
struct OperationCancelGuard(Cancellation);

impl Drop for OperationCancelGuard {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn cancel(
    trigger: On<UiInput<McpServerCancelRequest>>,
    bindings: Query<&EntityTarget<McpConnectionOperation>>,
    operations: Query<(
        Option<&Cancellation>,
        Option<&PendingMcpOperation>,
        Option<&auth::Source>,
    )>,
    mut states: Query<&mut McpPageState>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
    if let Ok(binding) = bindings.get(target) {
        let entity = binding.entity();
        if let Ok((cancellation, pending, source)) = operations.get(entity) {
            if let Some(cancellation) = cancellation {
                cancellation.cancel();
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
    trigger: On<UiInput<vmux_api::PageReady>>,
    pages: Query<&vmux_ecs::PageMetadata>,
    owners: Query<&SetupOwner>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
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
        commands.trigger(UiInput {
            webview: target,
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
        && let Ok(cancellation) = cancellations.get(binding.entity())
    {
        cancellation.cancel();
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
    trigger: On<UiInput<McpServersRequest>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let target = trigger.event().webview;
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
    trigger: On<UiInput<McpServerRequest>>,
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
    let target = trigger.event().webview;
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
            OperationCancelGuard(cancellation.clone()),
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
                && binding.is_some_and(|binding| binding.entity() == entity)
        });
        if !active {
            cancellation.cancel();
        }
    }
}

fn publish_mcp_authorization(
    urls: Query<(Entity, &McpAuthorizationUrl, Option<&OperationTarget>)>,
    mut states: Query<(&mut McpPageState, &EntityTarget<McpConnectionOperation>)>,
    browsers: Option<NonSend<Browsers>>,
    mut open_browsers: MessageWriter<vmux_ecs::browser::BrowserOpenRequest>,
    mut commands: Commands,
) {
    for (entity, url, target) in &urls {
        commands.entity(entity).remove::<McpAuthorizationUrl>();
        let Some(target) = target else {
            continue;
        };
        let page = target.entity();
        let Ok((mut state, binding)) = states.get_mut(page) else {
            continue;
        };
        if state.generation != url.generation || binding.entity() != entity {
            continue;
        }
        if browsers
            .as_deref()
            .is_some_and(|browsers| !browsers.can_emit_to(&page))
        {
            continue;
        }
        open_browsers.write(vmux_ecs::browser::BrowserOpenRequest {
            source: page,
            url: url.authorization.url.clone(),
        });
        state.authorization = Some(url.authorization.clone());
    }
}

fn retire_mcp_operations(
    done: Query<
        (
            Entity,
            &McpCompletion,
            Option<&OperationTarget>,
            &EntityTarget<McpCatalogServer>,
        ),
        (
            With<McpConnectionOperation>,
            Without<auth::Active>,
            Without<remove::Active>,
            Without<PendingMcpOperation>,
        ),
    >,
    mut states: Query<(&mut McpPageState, &EntityTarget<McpConnectionOperation>)>,
    mut servers: Query<&mut McpServerClaim, With<McpCatalogServer>>,
    mut commands: Commands,
) {
    for (entity, result, target, server) in &done {
        if let Ok(mut claim) = servers.get_mut(server.entity())
            && claim.operation == Some(entity)
        {
            claim.operation = None;
        }
        if let Some(target) = target
            && let Ok((mut state, binding)) = states.get_mut(target.entity())
            && binding.entity() == entity
        {
            commands
                .entity(target.entity())
                .remove::<EntityTarget<McpConnectionOperation>>();
            commands.entity(target.entity()).insert(PendingMcpSnapshot {
                generation: state.generation,
                result: Some(result.clone()),
            });
            state.loading = true;
            state.authorization = None;
            commands.trigger(ConnectorConnectionCompleted(McpServerResult {
                id: result.id.clone(),
                operation: if result.disconnect {
                    McpServerOperation::Disconnect
                } else {
                    McpServerOperation::Connect
                },
                success: result.success,
                message: result.message.clone(),
            }));
        }
        commands.entity(entity).remove::<(
            McpConnectionOperation,
            OperationRetained,
            McpCompletion,
            Cancellation,
            OperationCancelGuard,
        )>();
    }
}

fn publish_mcp_connections(
    states: Query<
        (
            Entity,
            &McpPageState,
            Option<&EntityTarget<McpConnectionOperation>>,
            Option<&PendingMcpSnapshot>,
            Option<&McpCompletion>,
        ),
        Changed<McpPageState>,
    >,
    projection: McpServerProjection,
    operations: Query<(Option<&PendingMcpOperation>, Option<&auth::Source>)>,
    snapshots: Query<(&SnapshotContext, &OperationTarget)>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let Some(browsers) = browsers else {
        return;
    };
    for (target, state, binding, snapshot, result) in &states {
        if !browsers.can_emit_to(&target) {
            continue;
        }
        let mut entries = Vec::new();
        if projection.version.valid && state.owner == projection.version.owner {
            for (name, server, facts) in &projection.servers {
                let Some(facts) = facts else {
                    continue;
                };
                let status = if !facts.readable {
                    McpServerStatus::Failed
                } else if facts.occupied && !facts.owned {
                    McpServerStatus::Configured
                } else if facts.owned && facts.authenticated {
                    McpServerStatus::Connected
                } else if facts.owned {
                    McpServerStatus::AuthenticationRequired
                } else {
                    McpServerStatus::Available
                };
                entries.push(McpServerEntry {
                    id: server.id.clone(),
                    name: name.as_str().to_owned(),
                    description: String::new(),
                    status,
                    account: facts.account.clone(),
                    setup_url: server.setup_url.clone(),
                });
            }
            for (name, server) in &projection.extras {
                entries.push(McpServerEntry {
                    id: server.id.clone(),
                    name: name.as_str().to_owned(),
                    description: server.description.clone(),
                    status: McpServerStatus::Configured,
                    account: None,
                    setup_url: None,
                });
            }
        }
        let mut pending = None;
        if let Some(binding) = binding
            && let Ok((request, task)) = operations.get(binding.entity())
        {
            pending = request
                .map(|request| (&request.id, request.disconnect))
                .or_else(|| task.map(|task| (&task.id, task.disconnect)));
        }
        if pending.is_none() && state.pending {
            if let Some(result) = snapshot.and_then(|snapshot| snapshot.result.as_ref()) {
                pending = Some((&result.id, result.disconnect));
            }
            for (snapshot, page) in &snapshots {
                if page.entity() == target
                    && let Some(result) = &snapshot.result
                {
                    pending = Some((&result.id, result.disconnect));
                }
            }
        }
        let pending = pending.map(|(id, disconnect)| McpServerPending {
            id: id.clone(),
            operation: if disconnect {
                McpServerOperation::Disconnect
            } else {
                McpServerOperation::Connect
            },
        });
        let result = result.map(|result| McpServerResult {
            id: result.id.clone(),
            operation: if result.disconnect {
                McpServerOperation::Disconnect
            } else {
                McpServerOperation::Connect
            },
            success: result.success,
            message: result.message.clone(),
        });
        commands.trigger(McpServersSnapshot {
            target,
            loading: state.loading,
            has_pending: pending.is_some(),
            servers: entries.clone(),
        });
        commands.trigger(UiStateWrite::<McpServersUiState>::from_event(
            target,
            &McpServersUiState {
                loaded: state.loaded
                    && projection.version.valid
                    && state.owner == projection.version.owner,
                loading: state.loading,
                servers: entries,
                pending,
                result,
                authorization: state.authorization.clone(),
                selected: Vec::new(),
            },
        ));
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
struct McpPageState {
    generation: u64,
    owner: Option<Entity>,
    loaded: bool,
    loading: bool,
    pending: bool,
    authorization: Option<McpAuthorization>,
}

#[derive(Component, Default)]
struct McpServerClaim {
    operation: Option<Entity>,
}

#[derive(Component, Clone, Default)]
struct McpServerFacts {
    occupied: bool,
    owned: bool,
    authenticated: bool,
    readable: bool,
    account: Option<String>,
}

#[derive(Component)]
struct McpConfiguredServer {
    id: String,
    description: String,
}

#[derive(Resource, Default)]
struct McpObservationVersion {
    next: u64,
    current: u64,
    owner: Option<Entity>,
    valid: bool,
    source_tick: Option<bevy::ecs::change_detection::Tick>,
}

#[derive(Component, Clone, serde::Serialize, serde::Deserialize)]
struct McpCompletion {
    id: String,
    disconnect: bool,
    success: bool,
    message: String,
}

#[derive(Component)]
struct McpAuthorizationUrl {
    generation: u64,
    authorization: McpAuthorization,
}

#[derive(Component)]
struct McpConnectionOperation;

#[derive(Component)]
struct PendingMcpOperation {
    generation: u64,
    owner: Entity,
    id: String,
    disconnect: bool,
}

#[derive(Component, Clone)]
struct PendingMcpSnapshot {
    generation: u64,
    result: Option<McpCompletion>,
}

#[derive(Component, Clone, Default)]
struct McpCatalogServer {
    setup_url: Option<String>,
    client_id: Option<String>,
    client_id_env: Option<String>,
    account_endpoint: Option<String>,
    id: String,
    url: String,
    scopes: Vec<String>,
}

impl McpCatalogServer {
    fn manifest(&self) -> McpServerManifest {
        McpServerManifest::http(&self.url)
    }

    fn device_client_id(&self) -> Option<String> {
        self.client_id_env
            .as_deref()
            .and_then(|key| std::env::var(key).ok())
            .or_else(|| self.client_id.clone())
            .filter(|id| !id.trim().is_empty())
    }

    fn authorizes(&self, resource: &str) -> bool {
        let Ok(stored) = url::Url::parse(resource) else {
            return false;
        };
        let Ok(requested) = url::Url::parse(&self.url) else {
            return false;
        };
        stored.scheme() == "https" && requested.scheme() == "https" && stored == requested
    }

    fn owns(&self, server: &McpServerManifest) -> bool {
        server == &self.manifest()
    }
}

fn spawn_mcp_catalog(features: Query<&FeatureManifest>, mut commands: Commands) {
    let mut ids = BTreeSet::new();
    for server in features.iter().flat_map(|feature| &feature.mcp_servers) {
        assert!(ids.insert(server.id.clone()), "duplicate MCP server ID");
        commands.spawn((
            Name::new(server.name.clone()),
            McpServerClaim::default(),
            McpCatalogServer {
                setup_url: server.setup_url.clone(),
                client_id: server.client_id.clone(),
                client_id_env: server.client_id_env.clone(),
                account_endpoint: server.account_endpoint.clone(),
                id: server.id.clone(),
                url: server.url.clone(),
                scopes: server.scopes.clone(),
            },
        ));
    }
}

#[derive(SystemParam)]
struct McpServerProjection<'w, 's> {
    servers: Query<
        'w,
        's,
        (
            &'static Name,
            &'static McpCatalogServer,
            Option<&'static McpServerFacts>,
        ),
    >,
    extras: Query<'w, 's, (&'static Name, &'static McpConfiguredServer)>,
    version: Res<'w, McpObservationVersion>,
}

#[cfg(test)]
mod tests {
    use super::{
        Cancellation, ConnectorConnectionCompleted, McpAuthorizationUrl, McpConnectionOperation,
        McpPageState, OperationCancelGuard, PendingMcpOperation,
    };
    use crate::driver::oauth::{DeviceToken, OauthCallback, OauthTransport};
    use bevy::prelude::*;
    use bevy_cef::prelude::UiInput;
    use parking_lot::Mutex;
    use vmux_api::mcp::{
        McpAuthorization, McpLinkOpenRequest, McpServerCancelRequest, McpServerRequest,
    };
    use vmux_ecs::{EntityTarget, OperationTarget};
    use vmux_feature::manifest::FeatureManifest;

    #[test]
    fn connector_links_open_in_app_and_queue_external_opening_only_on_request() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        app.world_mut()
            .spawn(FeatureManifest::of::<crate::Feature>().clone());
        app.update();
        let url = "https://github.com/login/device";
        let target = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                pending: true,
                authorization: Some(McpAuthorization {
                    url: url.into(),
                    code: Some("ABCD-1234".into()),
                }),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiInput {
            webview: target,
            payload: McpLinkOpenRequest {
                url: url.into(),
                external: false,
            },
        });
        app.world_mut().flush();
        let opens = app
            .world_mut()
            .resource_mut::<Messages<vmux_ecs::browser::BrowserOpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(opens.len(), 1);
        assert!(opens[0].source == target && opens[0].url == url);
        app.world_mut().trigger(UiInput {
            webview: target,
            payload: McpLinkOpenRequest {
                url: url.into(),
                external: true,
            },
        });
        app.world_mut().flush();
        let mut links = app.world_mut().query::<(&super::ExternalLink, &ChildOf)>();
        let requested = links.iter(app.world()).collect::<Vec<_>>();
        assert_eq!(requested.len(), 1);
        assert_eq!(requested[0].0.0, url);
        assert_eq!(requested[0].1.parent(), target);
        assert!(
            app.world()
                .resource::<Messages<super::PageOpenRequest>>()
                .is_empty()
        );
    }

    #[test]
    fn connector_links_reject_unpublished_urls_and_non_https_schemes() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        let target = app.world_mut().spawn(McpPageState::default()).id();
        for url in [
            "https://example.com",
            "file:///tmp/private",
            "javascript:alert(1)",
        ] {
            app.world_mut().trigger(UiInput {
                webview: target,
                payload: McpLinkOpenRequest {
                    url: url.into(),
                    external: false,
                },
            });
        }
        app.world_mut().flush();
        assert!(
            app.world()
                .resource::<Messages<super::PageOpenRequest>>()
                .is_empty()
        );
        let mut links = app.world_mut().query::<&super::ExternalLink>();
        assert_eq!(links.iter(app.world()).count(), 0);
    }

    #[test]
    fn sign_in_progress_opens_from_its_setup_page_and_keeps_the_verification_code() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        let authorization = McpAuthorization {
            url: "https://github.com/login/device".into(),
            code: Some("ABCD-1234".into()),
        };
        let target = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                pending: true,
                ..Default::default()
            })
            .id();
        let operation = app
            .world_mut()
            .spawn((
                McpConnectionOperation,
                OperationTarget::new(target),
                McpAuthorizationUrl {
                    generation: 1,
                    authorization: authorization.clone(),
                },
            ))
            .id();
        app.world_mut()
            .entity_mut(target)
            .insert(EntityTarget::<McpConnectionOperation>::new(operation));
        app.update();
        let opens = app
            .world_mut()
            .resource_mut::<Messages<vmux_ecs::browser::BrowserOpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(opens.len(), 1);
        assert!(opens[0].source == target && opens[0].url == authorization.url);
        assert_eq!(
            app.world()
                .get::<McpPageState>(target)
                .unwrap()
                .authorization,
            Some(authorization)
        );
    }

    #[test]
    fn leaving_a_setup_page_cancels_polling_without_removing_its_account() {
        for destination in [
            "vmux://tools/connectors",
            "vmux://tools/connectors/linear/setup",
            "vmux://start/",
        ] {
            let mut app = App::new();
            app.add_plugins(super::McpConnectionPlugin);
            let cancellation = Cancellation::default();
            let owner = app.world_mut().spawn_empty().id();
            let target = app
                .world_mut()
                .spawn((
                    super::SetupOwner(vmux_api::mcp::ConnectorSetupRoute("github".into())),
                    vmux_ecs::PageMetadata {
                        url: destination.into(),
                        ..Default::default()
                    },
                    McpPageState {
                        generation: 1,
                        owner: Some(owner),
                        loaded: true,
                        pending: true,
                        ..Default::default()
                    },
                ))
                .id();
            let operation = app
                .world_mut()
                .spawn((
                    McpConnectionOperation,
                    OperationTarget::new(target),
                    cancellation.clone(),
                    PendingMcpOperation {
                        generation: 1,
                        owner,
                        id: "github".into(),
                        disconnect: false,
                    },
                ))
                .id();
            app.world_mut()
                .entity_mut(target)
                .insert(EntityTarget::<McpConnectionOperation>::new(operation));
            app.world_mut().trigger(UiInput {
                webview: target,
                payload: vmux_api::PageReady {},
            });
            app.world_mut().flush();
            assert!(cancellation.check().is_err());
            let state = app.world().get::<McpPageState>(target).unwrap();
            assert!(!state.pending && state.authorization.is_none());
        }
    }

    #[test]
    fn closing_setup_reports_cancellation_even_before_sign_in_starts() {
        for running in [false, true] {
            let recorded = std::sync::Arc::new(Mutex::new(Vec::new()));
            let received = recorded.clone();
            let mut app = App::new();
            app.add_plugins(super::McpConnectionPlugin).add_observer(
                move |event: On<ConnectorConnectionCompleted>| {
                    received.lock().push(event.event().0.clone());
                },
            );
            let cancellation = Cancellation::default();
            let owner = app
                .world_mut()
                .spawn((
                    super::SetupOwner(vmux_api::mcp::ConnectorSetupRoute("github".into())),
                    McpPageState::default(),
                ))
                .id();
            if running {
                let operation = app
                    .world_mut()
                    .spawn((McpConnectionOperation, cancellation.clone()))
                    .id();
                app.world_mut()
                    .entity_mut(owner)
                    .insert(EntityTarget::<McpConnectionOperation>::new(operation));
            }
            app.world_mut().entity_mut(owner).despawn();
            app.world_mut().flush();
            let outcomes = recorded.lock();
            assert_eq!(outcomes.len(), 1);
            assert_eq!(outcomes[0].id, "github");
            assert!(!outcomes[0].success);
            assert_eq!(cancellation.check().is_err(), running);
        }
    }

    #[test]
    fn disposing_an_authentication_operation_cancels_its_polling() {
        let cancellation = Cancellation::default();
        let mut app = App::new();
        let entity = app
            .world_mut()
            .spawn(OperationCancelGuard(cancellation.clone()))
            .id();
        app.world_mut().despawn(entity);
        assert!(cancellation.check().is_err());
    }

    #[test]
    fn device_authorization_waits_slows_down_and_stops_on_denial_or_expiry() {
        let mut interval = 5;
        for error in ["authorization_pending", "slow_down"] {
            let response: DeviceToken =
                serde_json::from_value(serde_json::json!({"error": error})).unwrap();
            assert!(response.poll(&mut interval).unwrap().is_none());
        }
        assert_eq!(interval, 10);
        for (error, message) in [
            ("access_denied", "Authentication was denied"),
            ("expired_token", "Authentication timed out"),
        ] {
            let response: DeviceToken =
                serde_json::from_value(serde_json::json!({"error": error})).unwrap();
            assert_eq!(response.poll(&mut interval).err().as_deref(), Some(message));
        }
        let response: DeviceToken = serde_json::from_value(
            serde_json::json!({"access_token": "approved", "expires_in": 28800}),
        )
        .unwrap();
        let token = response.poll(&mut interval).unwrap().unwrap();
        assert_eq!(token.access_token, "approved");
        assert_eq!(token.expires_in, Some(28800));
    }

    #[test]
    fn cancelling_device_sign_in_interrupts_the_polling_wait() {
        let cancellation = Cancellation::default();
        cancellation.cancel();
        let started = std::time::Instant::now();
        assert!(
            cancellation
                .wait(std::time::Duration::from_secs(30))
                .is_err()
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn snapshot_requests_are_retained_before_the_browser_is_ready() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        let target = app.world_mut().spawn_empty().id();
        app.world_mut()
            .trigger(super::McpSnapshotRequest { target });
        app.world_mut().flush();
        assert!(app.world().get::<McpPageState>(target).unwrap().loading);
        assert!(
            app.world()
                .get::<super::PendingMcpSnapshot>(target)
                .is_some()
        );
    }

    #[test]
    fn only_connector_pages_load_account_connections_on_page_ready() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        for (url, should_load) in [
            ("vmux://tools/connectors", true),
            ("vmux://connectors/", true),
            ("vmux://tools/mcp", false),
            ("vmux://tools/acp", false),
        ] {
            let target = app
                .world_mut()
                .spawn(vmux_ecs::PageMetadata {
                    url: url.into(),
                    ..Default::default()
                })
                .id();
            app.world_mut().trigger(UiInput {
                webview: target,
                payload: vmux_api::PageReady {},
            });
            app.update();
            assert_eq!(
                app.world().get::<McpPageState>(target).is_some(),
                should_load,
                "{url}"
            );
        }
    }

    #[test]
    fn oauth_callback_requires_the_matching_state() {
        assert_eq!(
            OauthCallback::parse_code("/callback?code=abc&state=expected", "expected").unwrap(),
            "abc"
        );
        assert!(OauthCallback::parse_code("/callback?code=abc&state=wrong", "expected").is_err());
    }

    #[test]
    fn oauth_endpoints_require_https() {
        let transport = OauthTransport::new().unwrap();
        assert!(
            transport
                .endpoint_url("http://example.com", "endpoint")
                .is_err()
        );
        assert!(
            transport
                .endpoint_url("https://example.com", "endpoint")
                .is_ok()
        );
    }

    #[test]
    fn authorization_metadata_preserves_the_issuer_path() {
        let transport = OauthTransport::new().unwrap();
        assert_eq!(
            transport
                .well_known_url(
                    "https://auth.example.com/tenant",
                    "issuer",
                    "oauth-authorization-server",
                    true,
                )
                .unwrap()
                .as_str(),
            "https://auth.example.com/.well-known/oauth-authorization-server/tenant"
        );
    }

    #[test]
    fn admission_uses_shared_server_facts_and_refuses_foreign_or_unreadable_slots() {
        for (occupied, owned, authenticated, readable, expected) in [
            (false, false, false, true, Some(false)),
            (true, true, true, true, Some(true)),
            (true, true, false, true, Some(false)),
            (true, false, false, true, None),
            (true, true, true, false, None),
        ] {
            let mut app = App::new();
            app.add_plugins(super::McpConnectionPlugin);
            let directory = tempfile::tempdir().unwrap();
            let profile = vmux_profile::Profile::named("admission-contract");
            let owner = app
                .world_mut()
                .spawn(vmux_ecs::profile::McpCredentials {
                    access: vmux_profile::mcp_credentials::McpCredentialAccess::default(),
                    storage: vmux_profile::mcp_credentials::McpCredentialStorage::at(
                        profile.clone(),
                        vmux_profile::ProfilePaths::at(profile, directory.path().to_path_buf()),
                    ),
                })
                .id();
            let tick = app
                .world()
                .entity(owner)
                .get_ref::<vmux_ecs::profile::McpCredentials>()
                .unwrap()
                .last_changed();
            {
                let mut version = app
                    .world_mut()
                    .resource_mut::<super::McpObservationVersion>();
                version.owner = Some(owner);
                version.source_tick = Some(tick);
                version.valid = true;
            }
            app.world_mut().spawn((
                Name::new("Linear"),
                super::McpCatalogServer {
                    id: "linear".into(),
                    url: "https://mcp.linear.app/mcp".into(),
                    scopes: Vec::new(),
                    ..Default::default()
                },
                super::McpServerClaim::default(),
                super::McpServerFacts {
                    occupied,
                    owned,
                    authenticated,
                    readable,
                    account: None,
                },
            ));
            let target = app
                .world_mut()
                .spawn(McpPageState {
                    generation: 1,
                    owner: Some(owner),
                    loaded: true,
                    ..Default::default()
                })
                .id();
            app.world_mut().trigger(UiInput {
                webview: target,
                payload: McpServerRequest {
                    id: "linear".into(),
                },
            });
            app.world_mut().trigger(UiInput {
                webview: target,
                payload: McpServerRequest {
                    id: "linear".into(),
                },
            });
            app.world_mut().flush();
            let operation = app
                .world()
                .get::<EntityTarget<McpConnectionOperation>>(target)
                .map(|target| target.entity());
            let queued =
                operation.and_then(|entity| app.world().get::<PendingMcpOperation>(entity));
            assert_eq!(queued.map(|operation| operation.disconnect), expected);
            if let Some(queued) = queued {
                assert_eq!(queued.generation, 2);
                assert_eq!(queued.owner, owner);
                assert_eq!(
                    app.world().get::<McpPageState>(target).unwrap().generation,
                    2
                );
            }
        }
    }

    #[test]
    fn one_server_binding_refuses_a_second_page_admission() {
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin);
        let directory = tempfile::tempdir().unwrap();
        let profile = vmux_profile::Profile::named("admission-contract");
        let owner = app
            .world_mut()
            .spawn(vmux_ecs::profile::McpCredentials {
                access: vmux_profile::mcp_credentials::McpCredentialAccess::default(),
                storage: vmux_profile::mcp_credentials::McpCredentialStorage::at(
                    profile.clone(),
                    vmux_profile::ProfilePaths::at(profile, directory.path().to_path_buf()),
                ),
            })
            .id();
        let tick = app
            .world()
            .entity(owner)
            .get_ref::<vmux_ecs::profile::McpCredentials>()
            .unwrap()
            .last_changed();
        {
            let mut version = app
                .world_mut()
                .resource_mut::<super::McpObservationVersion>();
            version.owner = Some(owner);
            version.source_tick = Some(tick);
            version.valid = true;
        }
        app.world_mut().spawn((
            Name::new("Linear"),
            super::McpCatalogServer {
                id: "linear".into(),
                url: "https://mcp.linear.app/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            },
            super::McpServerClaim::default(),
            super::McpServerFacts {
                occupied: false,
                owned: false,
                authenticated: false,
                readable: true,
                account: None,
            },
        ));
        let first = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                owner: Some(owner),
                ..Default::default()
            })
            .id();
        let second = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                owner: Some(owner),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiInput {
            webview: first,
            payload: McpServerRequest {
                id: "linear".into(),
            },
        });
        app.world_mut().trigger(UiInput {
            webview: second,
            payload: McpServerRequest {
                id: "linear".into(),
            },
        });
        app.world_mut().flush();
        assert!(
            app.world()
                .get::<EntityTarget<McpConnectionOperation>>(first)
                .is_some()
        );
        assert!(
            app.world()
                .get::<EntityTarget<McpConnectionOperation>>(second)
                .is_none()
        );
    }

    #[test]
    fn cancelling_detaches_old_operation_and_reports_cancellation_once() {
        let recorded = std::sync::Arc::new(Mutex::new(Vec::new()));
        let received = recorded.clone();
        let mut app = App::new();
        app.add_plugins(super::McpConnectionPlugin).add_observer(
            move |event: On<ConnectorConnectionCompleted>| {
                received.lock().push(event.event().0.clone());
            },
        );
        let cancellation = Cancellation::default();
        let owner = app.world_mut().spawn_empty().id();
        let server = app
            .world_mut()
            .spawn((
                super::McpCatalogServer {
                    id: "github".into(),
                    url: "https://api.githubcopilot.com/mcp/".into(),
                    ..Default::default()
                },
                super::McpServerClaim::default(),
            ))
            .id();
        let view = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                owner: Some(owner),
                pending: true,
                ..Default::default()
            })
            .id();
        let operation = app
            .world_mut()
            .spawn((
                McpConnectionOperation,
                OperationTarget::new(view),
                EntityTarget::<super::McpCatalogServer>::new(server),
                cancellation.clone(),
                PendingMcpOperation {
                    generation: 1,
                    owner,
                    id: "github".into(),
                    disconnect: false,
                },
            ))
            .id();
        app.world_mut()
            .entity_mut(view)
            .insert(EntityTarget::<McpConnectionOperation>::new(operation));
        app.world_mut()
            .entity_mut(server)
            .insert(super::McpServerClaim {
                operation: Some(operation),
            });
        app.world_mut().trigger(UiInput {
            webview: view,
            payload: McpServerCancelRequest,
        });
        app.update();
        assert!(cancellation.check().is_err());
        assert_eq!(recorded.lock().len(), 1);
        assert!(!recorded.lock()[0].success);
        assert_eq!(
            app.world()
                .get::<super::McpServerClaim>(server)
                .unwrap()
                .operation,
            None
        );
        assert!(
            app.world()
                .get::<EntityTarget<McpConnectionOperation>>(view)
                .is_none()
        );
    }
}
