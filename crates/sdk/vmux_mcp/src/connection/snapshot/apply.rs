use std::collections::{BTreeSet, HashMap};

use bevy_app::prelude::*;
use bevy_ecs::change_detection::Tick;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    AsyncIoTask, EntityTarget, OperationCompleted, OperationRetained, OperationTarget, TaskError,
};

use super::super::{
    CatalogResourceAuthorized, CatalogServerRule, McpCatalogServer, McpCompletion,
    McpConfiguredServer, McpObservationVersion, McpPageState, McpServerFacts, auth,
};
use super::{
    CredentialLease, CredentialLeaseTask, CredentialReadOutcome, CredentialReadTask,
    PendingCredentialRead, Reading, Ready, Refused, SnapshotContext, SnapshotMcp, SnapshotPaths,
    SnapshotServerFacts, Stage,
};
use crate::mcp_config::ConfigScope;
use crate::{McpResolveOutcome, PendingMcpResolve};
use vmux_profile::mcp_credentials::McpTokenExpiringSoon;
use vmux_tool::Store;
use vmux_tool::storage::StoreLease;

pub(super) struct ApplyPlugin;

impl Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Commit, Phase::Wake).chain().in_set(Stage::Apply),
        )
        .add_systems(
            Update,
            (drain, materialize, finish).chain().in_set(Phase::Commit),
        )
        .add_systems(Update, (ApplyDeferred, wake).chain().in_set(Phase::Wake));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Commit,
    Wake,
}

fn drain(
    reads: Query<(
        Entity,
        &EntityTarget<SnapshotContext>,
        &EntityTarget<McpCatalogServer>,
        &CredentialReadOutcome,
        Option<&PendingCredentialRead>,
    )>,
    snapshots: Query<(&SnapshotMcp, Has<Refused>)>,
    catalog: Query<Ref<McpCatalogServer>>,
    mut commands: Commands,
) {
    for (entity, parent, server_entity, result, request) in &reads {
        commands.entity(entity).remove::<(
            PendingCredentialRead,
            CredentialReadOutcome,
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
        let configured = manifest
            .0
            .as_ref()
            .ok()
            .and_then(|servers| servers.iter().find(|candidate| candidate.id == server.id));
        let occupied = configured.is_some();
        let rule = CatalogServerRule::from(&*server);
        let owned = configured.is_some_and(|configured| {
            configured.source == ConfigScope::Global && rule == configured.spec
        });
        let authenticated = current
            && !refused
            && owned
            && result.0.as_ref().is_ok_and(|secret| {
                secret.as_ref().is_some_and(|secret| {
                    CatalogResourceAuthorized::from((&rule, secret.0.resource.as_str())).0
                        && (!McpTokenExpiringSoon::from(&secret.0).0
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
    snapshots: Query<(Entity, &SnapshotContext, &SnapshotMcp, Has<Refused>), With<Reading>>,
    reads: Query<(
        &EntityTarget<SnapshotContext>,
        &EntityTarget<McpCatalogServer>,
        Option<&SnapshotServerFacts>,
        Option<&McpServerFacts>,
    )>,
    catalog: Query<(Entity, Ref<McpCatalogServer>)>,
    extras: Query<Entity, With<McpConfiguredServer>>,
    mut versions: Query<&mut McpObservationVersion>,
    mut commands: Commands,
) {
    let mut latest_by_owner = HashMap::<Entity, u64>::new();
    for (entity, snapshot, manifest, refused) in &snapshots {
        if refused || manifest.0.is_err() {
            continue;
        }
        if reads.iter().any(|(parent, _, facts, _)| {
            vmux_ecs::EntityTargetOps(*parent).entity() == entity && facts.is_none()
        }) {
            continue;
        }
        let base = versions.get(snapshot.owner).map_or(0, |v| v.current);
        let entry = latest_by_owner.entry(snapshot.owner).or_insert(base);
        *entry = (*entry).max(snapshot.sequence);
    }
    for (entity, snapshot, manifest, refused) in &snapshots {
        if reads.iter().any(|(parent, _, facts, _)| {
            vmux_ecs::EntityTargetOps(*parent).entity() == entity && facts.is_none()
        }) {
            continue;
        }
        commands.entity(entity).remove::<Reading>().insert(Ready);
        let latest = latest_by_owner.get(&snapshot.owner).copied().unwrap_or(0);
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
        for server in manifest {
            if ids.contains(server.id.as_str()) || server.id == "vmux" {
                continue;
            }
            commands.spawn((
                Name::new(server.id.clone()),
                McpConfiguredServer {
                    id: server.id.clone(),
                    description: String::from(server),
                },
            ));
        }
        if let Ok(mut version) = versions.get_mut(snapshot.owner) {
            version.current = snapshot.sequence;
            version.source_tick = Some(snapshot.source_tick);
            version.valid = true;
        } else {
            commands
                .entity(snapshot.owner)
                .try_insert(McpObservationVersion {
                    next: snapshot.sequence,
                    current: snapshot.sequence,
                    source_tick: Some(snapshot.source_tick),
                    valid: true,
                });
        }
    }
}

fn finish(
    snapshots: Query<
        (
            Entity,
            &SnapshotContext,
            Option<&SnapshotMcp>,
            Option<&Refused>,
            Option<&OperationTarget>,
        ),
        (
            Without<AsyncIoTask<StoreLease>>,
            Without<PendingMcpResolve>,
            Without<CredentialLeaseTask>,
            Or<(With<Ready>, With<Refused>)>,
        ),
    >,
    reads: Query<(
        Entity,
        &EntityTarget<SnapshotContext>,
        Has<CredentialReadTask>,
        Has<PendingCredentialRead>,
    )>,
    mut states: Query<&mut McpPageState>,
    mut versions: Query<&mut McpObservationVersion>,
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
        if refused.is_none() && result.is_err() {
            if let Ok(mut version) = versions.get_mut(snapshot.owner) {
                if snapshot.sequence >= version.current {
                    version.current = snapshot.sequence;
                    version.source_tick = Some(snapshot.source_tick);
                    version.valid = false;
                }
            } else {
                commands
                    .entity(snapshot.owner)
                    .try_insert(McpObservationVersion {
                        next: snapshot.sequence,
                        current: snapshot.sequence,
                        source_tick: Some(snapshot.source_tick),
                        valid: false,
                    });
            }
        }
        for mut state in &mut states {
            if state.owner == Some(snapshot.owner) {
                state.set_changed();
            }
        }
        let valid_owner = versions.get(snapshot.owner).is_ok_and(|v| v.valid);
        if let Some(target) = target
            && let Ok(mut state) = states.get_mut(target.entity())
            && state.generation == snapshot.generation
        {
            state.loading = false;
            state.pending = false;
            state.loaded = result.is_ok() && valid_owner;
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
            SnapshotPaths,
            SnapshotMcp,
            CredentialLease,
            StoreLease,
            TaskError<StoreLease>,
            Store,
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
    _pending: Populated<
        Entity,
        Or<(
            Added<SnapshotContext>,
            Added<StoreLease>,
            Added<PendingMcpResolve>,
            Added<McpResolveOutcome>,
            Added<CredentialLeaseTask>,
            Added<CredentialLease>,
            Added<CredentialReadTask>,
            Added<CredentialReadOutcome>,
        )>,
    >,
    If(wake): If<Res<vmux_ecs::JobWake>>,
) {
    wake.0.wake_by_ref();
}
