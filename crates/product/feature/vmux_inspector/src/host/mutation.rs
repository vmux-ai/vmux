use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{InspectorEffectKind, MutationActor};
use vmux_ecs::UiEvent;
use vmux_inspect::{
    InspectMutateComponentRequest, InspectMutateComponentResponse, InspectMutationUnlockRequest,
    InspectMutationUnlockResponse, InspectProbeUpdateSet, InspectRollbackMutationRequest,
    InspectRollbackMutationResponse, MUTATION_BUILD_ENABLED,
};

use super::InspectorSession;
use super::service_bridge::RuntimeScope;
use super::session::InspectorSessions;
use crate::{
    InspectorMutateComponentRequest, InspectorMutationUnlockRequest,
    InspectorRollbackMutationRequest,
};

pub(super) struct MutationHostPlugin;

impl Plugin for MutationHostPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingMutations>()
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
struct PendingMutations {
    next_id: u64,
    requests: HashMap<u64, Entity>,
}

fn on_unlock(
    event: On<UiEvent<InspectorMutationUnlockRequest>>,
    scope: RuntimeScope,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<InspectMutationUnlockRequest>,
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
    if event.payload.unlocked && scope.is_external(&session) {
        session.mutation_unlocked = false;
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    pending.next_id = pending.next_id.wrapping_add(1);
    let correlation_id = pending.next_id;
    pending.requests.insert(correlation_id, page);
    requests.write(InspectMutationUnlockRequest {
        correlation_id,
        unlocked: event.payload.unlocked,
        actor: MutationActor::Human,
    });
}

fn on_mutate(
    event: On<UiEvent<InspectorMutateComponentRequest>>,
    scope: RuntimeScope,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<InspectMutateComponentRequest>,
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
    if scope.is_external(&session) {
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    pending.next_id = pending.next_id.wrapping_add(1);
    let correlation_id = pending.next_id;
    pending.requests.insert(correlation_id, page);
    requests.write(InspectMutateComponentRequest {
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
    scope: RuntimeScope,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
    mut requests: MessageWriter<InspectRollbackMutationRequest>,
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
    if scope.is_external(&session) {
        session.status_error =
            Some("Live ECS mutation is restricted to the local dev runtime".to_string());
        session.dirty = true;
        return;
    }
    pending.next_id = pending.next_id.wrapping_add(1);
    let correlation_id = pending.next_id;
    pending.requests.insert(correlation_id, page);
    requests.write(InspectRollbackMutationRequest {
        correlation_id,
        mutation_id: event.payload.mutation_id.clone(),
        actor: event.payload.actor,
    });
}

fn consume_unlock_responses(
    mut responses: MessageReader<InspectMutationUnlockResponse>,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
) {
    for resp in responses.read() {
        let Some(page) = pending.requests.remove(&resp.correlation_id) else {
            continue;
        };
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        session.mutation_unlocked = resp.unlocked && resp.allowed;
        session.status_error = resp.error.clone();
        session.dirty = true;
    }
}

fn consume_mutate_responses(
    mut responses: MessageReader<InspectMutateComponentResponse>,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
) {
    for resp in responses.read() {
        let Some(page) = pending.requests.remove(&resp.correlation_id) else {
            continue;
        };
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        match &resp.result {
            Ok(record) => {
                session.status_error = None;
                session.mutations.insert(0, record.clone());
                session.mutations.truncate(16);
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::MutatedComponent,
                    record.mutation_id.clone(),
                );
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::Error,
                    error.clone(),
                );
            }
        }
    }
}

fn consume_rollback_responses(
    mut responses: MessageReader<InspectRollbackMutationResponse>,
    mut pending: ResMut<PendingMutations>,
    mut sessions: Query<&mut InspectorSession>,
) {
    for resp in responses.read() {
        let Some(page) = pending.requests.remove(&resp.correlation_id) else {
            continue;
        };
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
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::RolledBackMutation,
                    resp.mutation_id.clone(),
                );
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::Error,
                    error.clone(),
                );
            }
        }
    }
}
