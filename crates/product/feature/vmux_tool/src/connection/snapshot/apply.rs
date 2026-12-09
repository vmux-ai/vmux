use std::collections::BTreeSet;

use bevy::ecs::change_detection::Tick;
use bevy::prelude::*;
use vmux_ecs::{EntityTarget, OperationCompleted, OperationRetained, OperationTarget};

use super::super::{
    McpCatalogServer, McpCompletion, McpConfiguredServer, McpObservationVersion, McpPageState,
    McpServerFacts, auth,
};
use super::{
    CredentialLease, CredentialLeaseTask, CredentialReadRequest, CredentialReadResult,
    CredentialReadTask, Reading, Ready, Refused, SnapshotContext, SnapshotManifest,
    SnapshotServerFacts, Stage,
};
use crate::ToolStore;
use crate::storage::{ReadRequest, ReadResult, StoreLease};

pub(super) struct ApplyPlugin;

impl Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (drain, materialize, finish, wake)
                .chain()
                .in_set(Stage::Apply),
        );
    }
}

fn drain(
    reads: Query<(
        Entity,
        &EntityTarget<SnapshotContext>,
        &EntityTarget<McpCatalogServer>,
        &CredentialReadResult,
        Option<&CredentialReadRequest>,
    )>,
    snapshots: Query<(&SnapshotManifest, Has<Refused>)>,
    catalog: Query<Ref<McpCatalogServer>>,
    mut commands: Commands,
) {
    for (entity, parent, server_entity, result, request) in &reads {
        commands.entity(entity).remove::<(
            CredentialReadRequest,
            CredentialReadResult,
            OperationRetained,
        )>();
        let Ok((manifest, refused)) = snapshots.get(vmux_ecs::EntityTargetOps(*parent).entity())
        else {
            commands.entity(entity).despawn();
            continue;
        };
        let server = catalog
            .get(vmux_ecs::EntityTargetOps(*server_entity).entity())
            .ok();
        let current = request.is_some_and(|request| {
            server.as_ref().is_some_and(|server| {
                request.source_tick == server.last_changed() && request.id == server.id
            })
        });
        let outcome = if refused || !current {
            Err("MCP credential observation was retired".to_owned())
        } else {
            result.0.as_ref().map(|_| ()).map_err(Clone::clone)
        };
        commands.trigger(OperationCompleted {
            entity,
            result: outcome,
        });
        if !current && !refused {
            commands
                .entity(vmux_ecs::EntityTargetOps(*parent).entity())
                .insert(Refused("MCP catalog server was replaced".into()));
        }
        let Some(server) = server else {
            commands.entity(entity).insert((
                SnapshotServerFacts {
                    source_tick: Tick::new(0),
                },
                McpServerFacts::default(),
            ));
            continue;
        };
        let occupied = manifest
            .0
            .as_ref()
            .is_ok_and(|manifest| manifest.mcp.servers.contains_key(&server.id));
        let owned = manifest.0.as_ref().is_ok_and(|manifest| {
            manifest
                .mcp
                .servers
                .get(&server.id)
                .is_some_and(|configured| {
                    crate::connection::McpCatalogServerOps(&server).owns(configured)
                })
        });
        let authenticated = current
            && !refused
            && owned
            && result.0.as_ref().is_ok_and(|secret| {
                secret.as_ref().is_some_and(|secret| {
                    crate::connection::McpCatalogServerOps(&server).authorizes(&secret.0.resource)
                        && (!secret.0.expires_soon()
                            || secret
                                .0
                                .refresh_token
                                .as_ref()
                                .is_some_and(|token| !token.is_empty()))
                })
            });
        let account = if authenticated {
            result
                .0
                .as_ref()
                .ok()
                .and_then(|secret| secret.as_ref())
                .and_then(|secret| secret.0.account.clone())
        } else {
            None
        };
        commands.entity(entity).insert((
            SnapshotServerFacts {
                source_tick: server.last_changed(),
            },
            McpServerFacts {
                occupied,
                owned,
                authenticated,
                readable: current && !refused && result.0.is_ok(),
                account,
            },
        ));
    }
}

fn materialize(
    snapshots: Query<(Entity, &SnapshotContext, &SnapshotManifest, Has<Refused>), With<Reading>>,
    reads: Query<(
        &EntityTarget<SnapshotContext>,
        &EntityTarget<McpCatalogServer>,
        Option<&SnapshotServerFacts>,
        Option<&McpServerFacts>,
    )>,
    catalog: Query<(Entity, Ref<McpCatalogServer>)>,
    extras: Query<Entity, With<McpConfiguredServer>>,
    mut version: ResMut<McpObservationVersion>,
    mut commands: Commands,
) {
    let mut latest = version.current;
    for (entity, snapshot, manifest, refused) in &snapshots {
        if refused || manifest.0.is_err() {
            continue;
        }
        if reads.iter().any(|(parent, _, facts, _)| {
            vmux_ecs::EntityTargetOps(*parent).entity() == entity && facts.is_none()
        }) {
            continue;
        }
        latest = latest.max(snapshot.sequence);
    }
    for (entity, snapshot, manifest, refused) in &snapshots {
        if reads.iter().any(|(parent, _, facts, _)| {
            vmux_ecs::EntityTargetOps(*parent).entity() == entity && facts.is_none()
        }) {
            continue;
        }
        commands.entity(entity).remove::<Reading>().insert(Ready);
        if refused || snapshot.sequence < latest {
            continue;
        }
        let Ok(manifest) = &manifest.0 else {
            continue;
        };
        let mut complete = true;
        for (server, source) in &catalog {
            if !reads.iter().any(|(parent, target, facts, _)| {
                vmux_ecs::EntityTargetOps(*parent).entity() == entity
                    && vmux_ecs::EntityTargetOps(*target).entity() == server
                    && facts.is_some_and(|facts| facts.source_tick == source.last_changed())
            }) {
                complete = false;
                break;
            }
        }
        if !complete {
            commands
                .entity(entity)
                .insert(Refused("MCP catalog changed while reading".into()));
            continue;
        }
        for (parent, server, _, facts) in &reads {
            if vmux_ecs::EntityTargetOps(*parent).entity() == entity
                && let Some(facts) = facts
            {
                commands
                    .entity(vmux_ecs::EntityTargetOps(*server).entity())
                    .insert(facts.clone());
            }
        }
        for old in &extras {
            commands.entity(old).despawn();
        }
        let mut ids = BTreeSet::new();
        for (_, server) in &catalog {
            ids.insert(server.id.clone());
        }
        for (id, server) in &manifest.mcp.servers {
            if ids.contains(id.as_str()) || id == "vmux" {
                continue;
            }
            let description = server
                .url
                .clone()
                .or_else(|| server.command.clone())
                .unwrap_or_else(|| format!("{:?}", server.transport).to_ascii_lowercase());
            commands.spawn((
                Name::new(id.clone()),
                McpConfiguredServer {
                    id: id.clone(),
                    description,
                },
            ));
        }
        version.current = snapshot.sequence;
        version.owner = Some(snapshot.owner);
        version.source_tick = Some(snapshot.source_tick);
        version.valid = true;
    }
}

fn finish(
    snapshots: Query<
        (
            Entity,
            &SnapshotContext,
            Option<&SnapshotManifest>,
            Option<&Refused>,
            Option<&OperationTarget>,
        ),
        (
            Without<ReadRequest>,
            Without<CredentialLeaseTask>,
            Or<(With<Ready>, With<Refused>)>,
        ),
    >,
    reads: Query<(
        Entity,
        &EntityTarget<SnapshotContext>,
        Has<CredentialReadTask>,
        Has<CredentialReadRequest>,
    )>,
    mut states: Query<&mut McpPageState>,
    mut version: ResMut<McpObservationVersion>,
    mut commands: Commands,
) {
    for (entity, snapshot, manifest, refused, target) in &snapshots {
        if reads.iter().any(|(_, parent, task, pending)| {
            vmux_ecs::EntityTargetOps(*parent).entity() == entity && (task || pending)
        }) {
            continue;
        }
        let result = match (refused, manifest) {
            (Some(reason), _) => Err(reason.0.clone()),
            (_, Some(manifest)) => manifest.0.as_ref().map(|_| ()).map_err(Clone::clone),
            _ => Err("MCP snapshot has no manifest".into()),
        };
        if refused.is_none() && result.is_err() && snapshot.sequence >= version.current {
            version.current = snapshot.sequence;
            version.owner = Some(snapshot.owner);
            version.source_tick = Some(snapshot.source_tick);
            version.valid = false;
        }
        for mut state in &mut states {
            if state.owner == Some(snapshot.owner) {
                state.set_changed();
            }
        }
        if let Some(target) = target
            && let Ok(mut state) = states.get_mut(target.entity())
            && state.generation == snapshot.generation
        {
            state.loading = false;
            state.pending = false;
            state.loaded = result.is_ok() && version.valid && version.owner == Some(snapshot.owner);
            let completion = match &result {
                Ok(()) => snapshot.result.clone(),
                Err(error) => Some(McpCompletion {
                    id: String::new(),
                    disconnect: false,
                    success: false,
                    message: error.clone(),
                }),
            };
            if let Some(completion) = completion {
                commands.entity(target.entity()).insert(completion);
            }
        }
        for (read, parent, _, _) in &reads {
            if vmux_ecs::EntityTargetOps(*parent).entity() == entity {
                commands.entity(read).despawn();
            }
        }
        commands.entity(entity).remove::<(
            SnapshotContext,
            SnapshotManifest,
            CredentialLease,
            StoreLease,
            ToolStore,
            auth::Credentials,
            OperationRetained,
            Ready,
            Reading,
            Refused,
        )>();
        commands.trigger(OperationCompleted { entity, result });
    }
}

fn wake(
    pending: Query<
        Entity,
        Or<(
            Added<SnapshotContext>,
            Added<CredentialLeaseTask>,
            Added<CredentialLease>,
            Added<CredentialReadTask>,
            Added<CredentialReadResult>,
            Added<ReadResult>,
        )>,
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    if !pending.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}
