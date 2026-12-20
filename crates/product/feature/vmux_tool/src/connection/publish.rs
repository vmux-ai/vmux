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
        app.add_systems(Startup, spawn_catalog)
            .add_systems(
                Update,
                (authorization, retire)
                    .chain()
                    .after(auth::AuthSet)
                    .after(remove::RemoveSet)
                    .before(SnapshotSet),
            )
            .add_systems(Update, connections.after(SnapshotSet).in_set(ConnectionSet));
    }
}

fn authorization(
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
        if state.generation != url.generation
            || vmux_ecs::EntityTargetOps(*binding).entity() != entity
        {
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

fn retire(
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
        if let Ok(mut claim) = servers.get_mut(vmux_ecs::EntityTargetOps(*server).entity())
            && claim.operation == Some(entity)
        {
            claim.operation = None;
        }
        if let Some(target) = target
            && let Ok((mut state, binding)) = states.get_mut(target.entity())
            && vmux_ecs::EntityTargetOps(*binding).entity() == entity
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

fn connections(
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
        let entries = projection.entries(state);
        let mut pending = binding
            .and_then(|b| operations.get(vmux_ecs::EntityTargetOps(*b).entity()).ok())
            .and_then(|(req, task)| {
                req.map(|r| (&r.id, r.disconnect))
                    .or_else(|| task.map(|t| (&t.id, t.disconnect)))
            });
        if pending.is_none() && state.pending {
            if let Some(res) = snapshot.and_then(|s| s.result.as_ref()) {
                pending = Some((&res.id, res.disconnect));
            }
            for (snapshot, page) in &snapshots {
                if page.entity() == target
                    && let Some(res) = &snapshot.result
                {
                    pending = Some((&res.id, res.disconnect));
                }
            }
        }
        let op = |disconnect| {
            if disconnect {
                McpServerOperation::Disconnect
            } else {
                McpServerOperation::Connect
            }
        };
        let pending = pending.map(|(id, disconnect)| McpServerPending {
            id: id.clone(),
            operation: op(disconnect),
        });
        let result = result.map(|r| McpServerResult {
            id: r.id.clone(),
            operation: op(r.disconnect),
            success: r.success,
            message: r.message.clone(),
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
                loaded: state.loaded && projection.is_valid(state),
                loading: state.loading,
                servers: entries,
                pending,
                result,
                authorization: state.authorization.clone(),
                selected: projection.selected(target),
            },
        ));
    }
}

fn spawn_catalog(features: Query<&FeatureManifest>, mut commands: Commands) {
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
    #[cfg(host)]
    access: Query<'w, 's, &'static crate::ConnectorAccess>,
    versions: Query<'w, 's, &'static McpObservationVersion>,
}

impl McpServerProjection<'_, '_> {
    fn is_valid(&self, state: &McpPageState) -> bool {
        state
            .owner
            .is_some_and(|owner| self.versions.get(owner).is_ok_and(|v| v.valid))
    }

    fn selected(&self, target: Entity) -> Vec<String> {
        #[cfg(host)]
        {
            self.access
                .get(target)
                .map(|access| access.0.clone())
                .unwrap_or_default()
        }
        #[cfg(not(host))]
        {
            let _ = target;
            Vec::new()
        }
    }

    fn entries(&self, state: &McpPageState) -> Vec<McpServerEntry> {
        let mut entries = Vec::new();
        if !self.is_valid(state) {
            return entries;
        }
        for (name, server, facts) in &self.servers {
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
                description: server.url.clone(),
                status,
                account: facts.account.clone(),
                setup_url: server.setup_url.clone(),
            });
        }
        for (name, server) in &self.extras {
            entries.push(McpServerEntry {
                id: server.id.clone(),
                name: name.as_str().to_owned(),
                description: server.description.clone(),
                status: McpServerStatus::Configured,
                account: None,
                setup_url: None,
            });
        }
        entries
    }
}
