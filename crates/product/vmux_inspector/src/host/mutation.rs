use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{InspectorEffect, InspectorEffectKind, MutationActor};
use vmux_ecs::{OperationTarget, UiEvent};
use vmux_inspect::{
    InspectProbeUpdateSet, MUTATION_BUILD_ENABLED, MutateComponentReply, MutateComponentRequest,
    MutationUnlockRequest, MutationUnlockResponse, RollbackMutationReply, RollbackMutationRequest,
};

use super::InspectorSession;
use super::socket_bridge::RuntimeTarget;
use crate::{
    InspectorMutateComponentRequest, InspectorMutationUnlockRequest,
    InspectorRollbackMutationRequest,
};

pub(super) struct MutationHostPlugin;

impl Plugin for MutationHostPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MutationSequence>()
            .add_observer(on_unlock)
            .add_observer(on_mutate)
            .add_observer(on_rollback)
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

fn on_unlock(
    event: On<UiEvent<InspectorMutationUnlockRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<MutationUnlockRequest>,
    mut commands: Commands,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if event.payload.unlocked && !MUTATION_BUILD_ENABLED {
        session.mutation_unlocked = false;
        session.status_error = Some("ECS mutation is disabled in release builds".to_string());
        session.dirty = true;
        return;
    }
    let is_external = !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
    if event.payload.unlocked && is_external {
        session.mutation_unlocked = false;
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    sequence.0 = sequence.0.wrapping_add(1);
    let correlation_id = sequence.0;
    commands.spawn((
        MutationRequestId(correlation_id),
        OperationTarget::new(page),
    ));
    requests.write(MutationUnlockRequest {
        correlation_id,
        unlocked: event.payload.unlocked,
        actor: MutationActor::Human,
    });
}

fn on_mutate(
    event: On<UiEvent<InspectorMutateComponentRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<MutateComponentRequest>,
    mut commands: Commands,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if !MUTATION_BUILD_ENABLED {
        session.status_error = Some("ECS mutation is disabled in release builds".to_string());
        session.dirty = true;
        return;
    }
    let is_external = !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
    if is_external {
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    sequence.0 = sequence.0.wrapping_add(1);
    let correlation_id = sequence.0;
    commands.spawn((
        MutationRequestId(correlation_id),
        OperationTarget::new(page),
    ));
    requests.write(MutateComponentRequest {
        correlation_id,
        entity: event.payload.entity,
        component_name: event.payload.component_name.clone(),
        field_path: event.payload.field_path.clone(),
        new_value_json: event.payload.new_value_json.clone(),
        actor: event.payload.actor,
    });
}

fn on_rollback(
    event: On<UiEvent<InspectorRollbackMutationRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sequence: ResMut<MutationSequence>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<RollbackMutationRequest>,
    mut commands: Commands,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if !MUTATION_BUILD_ENABLED {
        session.status_error = Some("ECS mutation is disabled in release builds".to_string());
        session.dirty = true;
        return;
    }
    let is_external = !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
    if is_external {
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    sequence.0 = sequence.0.wrapping_add(1);
    let correlation_id = sequence.0;
    commands.spawn((
        MutationRequestId(correlation_id),
        OperationTarget::new(page),
    ));
    requests.write(RollbackMutationRequest {
        correlation_id,
        mutation_id: event.payload.mutation_id.clone(),
        actor: event.payload.actor,
    });
}

fn consume_unlock_responses(
    mut responses: PopulatedMessageReader<MutationUnlockResponse>,
    pending: Query<(Entity, &MutationRequestId, &OperationTarget)>,
    mut sessions: Query<&mut InspectorSession>,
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
    mut sessions: Query<&mut InspectorSession>,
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
    mut sessions: Query<&mut InspectorSession>,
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
