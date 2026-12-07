use std::collections::BTreeSet;

use bevy::app::{App, Plugin, Startup, Update};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_api::mcp::{
    McpServerEntry, McpServerOperation, McpServerPending, McpServerResult, McpServerStatus,
    McpServersUiState,
};
use vmux_ecs::{EntityTarget, OperationRetained, OperationTarget, UiStateWrite};
use vmux_feature::manifest::FeatureManifest;

use super::snapshot::{SnapshotContext, SnapshotSet};
use super::{
    Cancellation, ConnectionSet, ConnectorConnectionCompleted, McpAuthorizationUrl,
    McpCatalogServer, McpCompletion, McpConfiguredServer, McpConnectionOperation,
    McpObservationVersion, McpPageState, McpServerClaim, McpServerFacts, McpServersSnapshot,
    OperationCancelGuard, PendingMcpOperation, PendingMcpSnapshot, auth, remove,
};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_mcp_catalog)
            .add_systems(
                Update,
                (publish_mcp_authorization, retire_mcp_operations)
                    .chain()
                    .after(auth::AuthSet)
                    .after(remove::RemoveSet)
                    .before(SnapshotSet),
            )
            .add_systems(
                Update,
                publish_mcp_connections
                    .after(SnapshotSet)
                    .in_set(ConnectionSet),
            );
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
pub(super) struct McpServerProjection<'w, 's> {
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
