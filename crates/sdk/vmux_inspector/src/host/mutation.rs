use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{InspectorEffect, InspectorEffectKind, MutationActor};
use vmux_ecs::OperationTarget;
use vmux_inspect::{
    InspectProbeUpdateSet, MUTATION_BUILD_ENABLED, MutateComponentReply,
    MutateComponentRequest as ProbeMutateComponentRequest,
    MutationUnlockRequest as ProbeMutationUnlockRequest, MutationUnlockResponse,
    RollbackMutationReply, RollbackMutationRequest as ProbeRollbackMutationRequest,
};

use super::socket_bridge::RuntimeTarget;
use super::{InspectorStage, Session};
use crate::{MutateComponentRequest, MutationUnlockRequest, RollbackMutationRequest};

pub(super) struct MutationHostPlugin;

impl Plugin for MutationHostPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MutationSequence>()
            .add_systems(
                Update,
                (unlock, mutate, rollback).in_set(InspectorStage::Handle),
            )
            .add_systems(
                Update,
                (
                    consume_unlock_responses,
                    consume_mutate_responses,
                    consume_rollback_responses,
                )
                    .after(InspectProbeUpdateSet),
            );
    }
}

#[derive(Resource, Default)]
struct MutationSequence(u64);

#[derive(Component)]
struct MutationRequestId(u64);

fn unlock(
    mut incoming: PopulatedMessageReader<MutationUnlockRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut Session>,
    mut requests: MessageWriter<ProbeMutationUnlockRequest>,
    mut commands: Commands,
) {
    for request in incoming.read() {
        let page = request.target;
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if request.unlocked && !MUTATION_BUILD_ENABLED {
            session.mutation_unlocked = false;
            session.status_error = Some("ECS mutation is disabled in release builds".to_string());
            session.dirty = true;
            continue;
        }
        let is_external = !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if request.unlocked && is_external {
            session.mutation_unlocked = false;
            session.status_error =
                Some("Live ECS mutation is restricted to the local dev runtime".to_string());
            session.dirty = true;
            continue;
        }
        sequence.0 = sequence.0.wrapping_add(1);
        let correlation_id = sequence.0;
        commands.spawn((
            MutationRequestId(correlation_id),
            OperationTarget::new(page),
        ));
        requests.write(ProbeMutationUnlockRequest {
            correlation_id,
            unlocked: request.unlocked,
            actor: MutationActor::Human,
        });
    }
}

fn mutate(
    mut incoming: PopulatedMessageReader<MutateComponentRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut Session>,
    mut requests: MessageWriter<ProbeMutateComponentRequest>,
    mut commands: Commands,
) {
    for request in incoming.read() {
        let page = request.target;
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if !MUTATION_BUILD_ENABLED {
            session.status_error = Some("ECS mutation is disabled in release builds".to_string());
            session.dirty = true;
            continue;
        }
        let is_external = !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if is_external {
            session.status_error =
                Some("Live ECS mutation is restricted to the local dev runtime".to_string());
            session.dirty = true;
            continue;
        }
        sequence.0 = sequence.0.wrapping_add(1);
        let correlation_id = sequence.0;
        commands.spawn((
            MutationRequestId(correlation_id),
            OperationTarget::new(page),
        ));
        requests.write(ProbeMutateComponentRequest {
            correlation_id,
            entity: request.entity,
            component_name: request.component_name.clone(),
            field_path: request.field_path.clone(),
            new_value_json: request.new_value_json.clone(),
            actor: request.actor,
        });
    }
}

fn rollback(
    mut incoming: PopulatedMessageReader<RollbackMutationRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut Session>,
    mut requests: MessageWriter<ProbeRollbackMutationRequest>,
    mut commands: Commands,
) {
    for request in incoming.read() {
        let page = request.target;
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if !MUTATION_BUILD_ENABLED {
            session.status_error = Some("ECS mutation is disabled in release builds".to_string());
            session.dirty = true;
            continue;
        }
        let is_external = !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if is_external {
            session.status_error =
                Some("Live ECS mutation is restricted to the local dev runtime".to_string());
            session.dirty = true;
            continue;
        }
        sequence.0 = sequence.0.wrapping_add(1);
        let correlation_id = sequence.0;
        commands.spawn((
            MutationRequestId(correlation_id),
            OperationTarget::new(page),
        ));
        requests.write(ProbeRollbackMutationRequest {
            correlation_id,
            mutation_id: request.mutation_id.clone(),
            actor: request.actor,
        });
    }
}

fn consume_unlock_responses(
    mut responses: PopulatedMessageReader<MutationUnlockResponse>,
    pending: Query<(Entity, &MutationRequestId, &OperationTarget)>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some((op_entity, _, target)) = pending
            .iter()
            .find(|(_, request_id, _)| request_id.0 == resp.correlation_id)
        else {
            continue;
        };
        let page = target.entity();
        commands.entity(op_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        session.mutation_unlocked = resp.unlocked && resp.allowed;
        session.status_error = resp.error.clone();
        session.dirty = true;
    }
}

fn consume_mutate_responses(
    mut responses: PopulatedMessageReader<MutateComponentReply>,
    pending: Query<(Entity, &MutationRequestId, &OperationTarget)>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some((op_entity, _, target)) = pending
            .iter()
            .find(|(_, request_id, _)| request_id.0 == resp.correlation_id)
        else {
            continue;
        };
        let page = target.entity();
        commands.entity(op_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        match &resp.result {
            Ok(record) => {
                session.status_error = None;
                session.mutations.insert(0, record.clone());
                session.mutations.truncate(16);
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::MutatedComponent,
                    message: record.mutation_id.clone(),
                };
                session.dirty = true;
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::Error,
                    message: error.clone(),
                };
                session.dirty = true;
            }
        }
    }
}

fn consume_rollback_responses(
    mut responses: PopulatedMessageReader<RollbackMutationReply>,
    pending: Query<(Entity, &MutationRequestId, &OperationTarget)>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some((op_entity, _, target)) = pending
            .iter()
            .find(|(_, request_id, _)| request_id.0 == resp.correlation_id)
        else {
            continue;
        };
        let page = target.entity();
        commands.entity(op_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        match &resp.result {
            Ok(()) => {
                session.status_error = None;
                if let Some(entry) = session
                    .mutations
                    .iter_mut()
                    .find(|item| item.mutation_id == resp.mutation_id)
                {
                    entry.rolled_back = true;
                }
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::RolledBackMutation,
                    message: resp.mutation_id.clone(),
                };
                session.dirty = true;
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::Error,
                    message: error.clone(),
                };
                session.dirty = true;
            }
        }
    }
}
