use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use apply::ApplyReflectedMutation;
pub(crate) use apply::ResolveComponentCommand;
use rollback::RollbackMutationCommand;

use crate::InspectProbeUpdateSet;
use crate::detail::TypeName;
use crate::mutate_value::{
    InspectMutateComponentRequest, InspectMutateComponentResponse, InspectMutationUnlockRequest,
    InspectMutationUnlockResponse, InspectRollbackMutationRequest, InspectRollbackMutationResponse,
    MutationAudit, MutationPolicy,
};
use crate::snapshot::{InspectSnapshotCaptureRequest, InspectSnapshotCaptured, SnapshotApplySet};

mod apply;
mod rollback;

pub(crate) struct MutationProbePlugin;

#[derive(Component)]
struct MutationRuntime;

impl Plugin for MutationProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StagedMutationSeq>()
            .add_message::<InspectMutationUnlockRequest>()
            .add_message::<InspectMutationUnlockResponse>()
            .add_message::<InspectMutateComponentRequest>()
            .add_message::<InspectMutateComponentResponse>()
            .add_message::<InspectRollbackMutationRequest>()
            .add_message::<InspectRollbackMutationResponse>()
            .add_systems(
                Update,
                stage_requests
                    .before(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
            )
            .add_systems(
                Update,
                finalize_mutations
                    .after(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
            );
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<MutationRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Inspect mutation"), MutationRuntime))
                    .id()
            });
        if world
            .query::<&MutationPolicy>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(MutationPolicy::default());
        }
        if world
            .query::<&SnapshotCursor>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(SnapshotCursor::default());
        }
    }
}

#[derive(Resource, Default)]
struct StagedMutationSeq {
    next_snapshot_corr: u64,
}

#[derive(Component, Default)]
struct SnapshotCursor(bevy_ecs::message::MessageCursor<InspectSnapshotCaptured>);

#[derive(Component)]
struct StagedMutation {
    snapshot_corr: u64,
    request: InspectMutateComponentRequest,
}

fn stage_requests(world: &mut World) {
    let unlocks: Vec<InspectMutationUnlockRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectMutationUnlockRequest>>()
        .drain()
        .collect();
    let mutations: Vec<InspectMutateComponentRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentRequest>>()
        .drain()
        .collect();
    let rollbacks: Vec<InspectRollbackMutationRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectRollbackMutationRequest>>()
        .drain()
        .collect();

    for req in unlocks {
        MutationUnlockCommand(req).apply(world);
    }
    for req in mutations {
        StageMutateCommand(req).apply(world);
    }
    for req in rollbacks {
        let correlation_id = req.correlation_id;
        let mutation_id = req.mutation_id.clone();
        let result = RollbackMutationCommand(req).apply(world);
        world.write_message(InspectRollbackMutationResponse {
            correlation_id,
            mutation_id,
            result,
        });
    }
}

struct MutationUnlockCommand(InspectMutationUnlockRequest);

impl Command for MutationUnlockCommand {
    type Out = ();

    fn apply(self, world: &mut World) {
        let req = self.0;
        let policy = world
            .query::<&MutationPolicy>()
            .iter(world)
            .next()
            .copied()
            .unwrap_or_default();
        if req.unlocked && (!cfg!(debug_assertions) || !policy.build_enabled) {
            let error = "ECS mutation is disabled in release builds".to_string();
            world.write_message(MutationAudit::message(
                "InspectMutationUnlockRequest",
                None,
                req.actor,
                format!("rejected unlock: {error}"),
            ));
            world.write_message(InspectMutationUnlockResponse {
                correlation_id: req.correlation_id,
                unlocked: false,
                allowed: false,
                error: Some(error),
            });
            return;
        }
        if let Ok(mut stored) = world.query::<&mut MutationPolicy>().single_mut(world) {
            stored.session_unlocked = req.unlocked;
        }
        let action = if req.unlocked { "unlocked" } else { "locked" };
        world.write_message(MutationAudit::message(
            "InspectMutationUnlockRequest",
            None,
            req.actor,
            format!("dev mutation session {action}"),
        ));
        world.write_message(InspectMutationUnlockResponse {
            correlation_id: req.correlation_id,
            unlocked: req.unlocked,
            allowed: policy.build_enabled && cfg!(debug_assertions),
            error: None,
        });
    }
}

struct StageMutateCommand(InspectMutateComponentRequest);

impl Command for StageMutateCommand {
    type Out = ();

    fn apply(self, world: &mut World) {
        let req = self.0;
        let policy = world
            .query::<&MutationPolicy>()
            .iter(world)
            .next()
            .copied()
            .unwrap_or_default();
        let rejection = if !cfg!(debug_assertions) || !policy.build_enabled {
            Some("ECS mutation is disabled in release builds".to_string())
        } else if !policy.session_unlocked {
            Some("Unlock dev mutation for this session before editing components".to_string())
        } else {
            None
        };
        if let Some(error) = rejection {
            world.write_message(MutationAudit::message(
                &req.component_name,
                Some(req.entity),
                req.actor,
                format!("rejected: {error}"),
            ));
            world.write_message(InspectMutateComponentResponse {
                correlation_id: req.correlation_id,
                result: Err(error),
            });
            return;
        }
        if let Err(error) = crate::mutate_value::PrevalidateMutateCommand(req.clone()).apply(world)
        {
            world.write_message(MutationAudit::message(
                &req.component_name,
                Some(req.entity),
                req.actor,
                format!("rejected mutation: {error}"),
            ));
            world.write_message(InspectMutateComponentResponse {
                correlation_id: req.correlation_id,
                result: Err(error),
            });
            return;
        }
        let short_name = TypeName(&req.component_name).short();
        let snap_corr = {
            let mut seq = world.resource_mut::<StagedMutationSeq>();
            seq.next_snapshot_corr = seq.next_snapshot_corr.wrapping_add(1);
            0x6d75_7400_0000_0000 | seq.next_snapshot_corr
        };
        world.spawn((
            Name::new(format!("StagedMutation {snap_corr}")),
            StagedMutation {
                snapshot_corr: snap_corr,
                request: req,
            },
        ));
        world.write_message(InspectSnapshotCaptureRequest {
            correlation_id: snap_corr,
            label: Some(format!("Pre-mutate {short_name}")),
        });
    }
}

fn finalize_mutations(world: &mut World) {
    let staged_entities: Vec<(Entity, u64)> = {
        let mut query = world.query::<(Entity, &StagedMutation)>();
        query
            .iter(world)
            .map(|(entity, staged)| (entity, staged.snapshot_corr))
            .collect()
    };
    let captured: Vec<InspectSnapshotCaptured> = world
        .resource_scope::<bevy_ecs::message::Messages<InspectSnapshotCaptured>, _>(
            |world, messages| {
                let Ok(mut cursor) = world.query::<&mut SnapshotCursor>().single_mut(world) else {
                    return Vec::new();
                };
                if staged_entities.is_empty() {
                    cursor.0.clear(&messages);
                    return Vec::new();
                }
                cursor
                    .0
                    .read(&messages)
                    .filter(|item| {
                        staged_entities
                            .iter()
                            .any(|(_, corr)| *corr == item.correlation_id)
                    })
                    .cloned()
                    .collect()
            },
        );
    if captured.is_empty() {
        return;
    }
    for snap in captured {
        let Some((staged_entity, _)) = staged_entities
            .iter()
            .copied()
            .find(|(_, corr)| *corr == snap.correlation_id)
        else {
            continue;
        };
        let Some(staged) = world
            .get_entity_mut(staged_entity)
            .ok()
            .and_then(|mut entity_mut| entity_mut.take::<StagedMutation>())
        else {
            continue;
        };
        world.despawn(staged_entity);
        let req = staged.request;
        let result = match snap.result {
            Ok(summary) => ApplyReflectedMutation {
                req: req.clone(),
                snapshot_id: summary.id,
            }
            .apply(world),
            Err(error) => Err(format!("pre-mutation snapshot failed: {error}")),
        };
        match &result {
            Ok(record) => {
                world.write_message(MutationAudit::message(
                    &record.component_name,
                    Some(record.entity),
                    record.actor,
                    format!(
                        "applied mutation {} (snapshot {}) on {}",
                        record.mutation_id, record.snapshot_id, record.short_name
                    ),
                ));
            }
            Err(error) => {
                world.write_message(MutationAudit::message(
                    &req.component_name,
                    Some(req.entity),
                    req.actor,
                    format!("rejected mutation: {error}"),
                ));
            }
        }
        world.write_message(InspectMutateComponentResponse {
            correlation_id: req.correlation_id,
            result,
        });
    }
}
