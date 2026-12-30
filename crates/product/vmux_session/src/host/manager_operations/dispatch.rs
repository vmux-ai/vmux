use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::ProfileId;
use vmux_ecs::{EntityTarget, OperationRetained, OperationState, OperationTarget, Uuid};

use super::{
    ArchiveOperation, CleanupOperation, DispatchSet, Dispatched, RestoreOperation, StageOperation,
};
use crate::{
    ProviderArchiveRequest, ProviderKind, ProviderSessionId, ProviderSessionKey,
    ProviderSessionRestoreRequest, ProviderStageChangeRequest, Session, SessionId,
};

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (stage, archive, cleanup, restore)
                .chain()
                .in_set(DispatchSet),
        );
    }
}

fn stage(
    operations: Populated<
        (
            Entity,
            &StageOperation,
            &OperationState,
            &Uuid,
            &EntityTarget<vmux_profile::ActiveProfile>,
            &ProfileId,
            &crate::provider::NativeContext,
            &vmux_ecs::Order,
            Option<&OperationTarget>,
            Option<&SessionId>,
            Option<&EntityTarget<crate::provider::Source>>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        Without<Dispatched>,
    >,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    sessions: Query<&SessionId, With<Session>>,
    providers: crate::provider::Entries,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    let active_context = crate::provider::NativeContext::capture(
        current.as_ref().map(|profile| profile.entity),
        current.as_ref().map(|profile| &profile.profile.0),
        current.as_ref().map(|profile| &profile.directories.0),
    );
    let mut ordered = operations.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(entity, _, _, _, _, _, _, order, ..)| (order.0, *entity));
    for (
        entity,
        operation,
        state,
        uuid,
        profile,
        profile_id,
        context,
        _order,
        target,
        id,
        source,
        kind,
        provider_id,
    ) in ordered
    {
        if *state != OperationState::Pending {
            commands
                .entity(entity)
                .insert(Dispatched)
                .remove::<OperationRetained>();
            continue;
        }
        let Some(target) = target else {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        };
        let profile_ok = *context == active_context
            && current.as_ref().is_some_and(|p| {
                p.entity == vmux_ecs::EntityTargetOps(*profile).entity()
                    && p.profile.0.id() == profile_id.0
            });
        if !profile_ok {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        }
        if let Some(id) = id {
            if sessions.get(target.entity()) != Ok(id) {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled))
                    .remove::<OperationRetained>();
                continue;
            }
            let mut request = crate::mutation::Request::local(
                id.clone(),
                crate::mutation::Mutation::change_stage(operation.stage.clone()),
            );
            request.operation.clone_from(&uuid.0);
            commands.write_message(request);
        } else if let (Some(source), Some(kind), Some(id)) = (source, kind, provider_id) {
            let valid = providers.record(target.entity()).is_some_and(|record| {
                record.source == vmux_ecs::EntityTargetOps(*source).entity()
                    && record.kind == kind
                    && record.id == id
            });
            if !valid {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled))
                    .remove::<OperationRetained>();
                continue;
            }
            commands.write_message(ProviderStageChangeRequest {
                kind: kind.clone(),
                id: id.clone(),
                stage: operation.stage.clone(),
                source_updated_at: operation.source_updated_at,
            });
        } else {
            continue;
        }
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}

fn archive(
    operations: Populated<
        (
            Entity,
            &ArchiveOperation,
            &Uuid,
            &EntityTarget<vmux_profile::ActiveProfile>,
            &ProfileId,
            &crate::provider::NativeContext,
            &vmux_ecs::Order,
            Option<&OperationTarget>,
            Option<&SessionId>,
            Option<&EntityTarget<crate::provider::Source>>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        Without<Dispatched>,
    >,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    sessions: Query<&SessionId, With<Session>>,
    providers: crate::provider::Entries,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    let active_context = crate::provider::NativeContext::capture(
        current.as_ref().map(|profile| profile.entity),
        current.as_ref().map(|profile| &profile.profile.0),
        current.as_ref().map(|profile| &profile.directories.0),
    );
    let mut ordered = operations.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(entity, _, _, _, _, _, order, ..)| (order.0, *entity));
    for (
        entity,
        operation,
        uuid,
        profile,
        profile_id,
        context,
        _order,
        target,
        id,
        source,
        kind,
        provider_id,
    ) in ordered
    {
        let Some(target) = target else {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled));
            continue;
        };
        let profile_ok = *context == active_context
            && current.as_ref().is_some_and(|p| {
                p.entity == vmux_ecs::EntityTargetOps(*profile).entity()
                    && p.profile.0.id() == profile_id.0
            });
        if !profile_ok {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled));
            continue;
        }
        if let Some(id) = id {
            if sessions.get(target.entity()) != Ok(id) {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled));
                continue;
            }
            let mut request = crate::mutation::Request::local(
                id.clone(),
                crate::mutation::Mutation::archive(
                    operation.archived.then_some(operation.accepted_at),
                ),
            );
            request.operation.clone_from(&uuid.0);
            commands.write_message(request);
        } else if let (Some(source), Some(kind), Some(id)) = (source, kind, provider_id) {
            let valid = providers.record(target.entity()).is_some_and(|record| {
                record.source == vmux_ecs::EntityTargetOps(*source).entity()
                    && record.kind == kind
                    && record.id == id
            });
            if !valid {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled));
                continue;
            }
        } else {
            continue;
        }
        if let (Some(kind), Some(id)) = (kind, provider_id) {
            commands.write_message(ProviderArchiveRequest {
                kind: kind.clone(),
                id: id.clone(),
                archived: operation.archived,
                source_updated_at: operation.accepted_at,
                native: operation.native,
            });
        }
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}

fn cleanup(
    operations: Populated<
        (
            Entity,
            Option<&OperationTarget>,
            Option<&EntityTarget<crate::provider::Source>>,
            Option<&SessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            &EntityTarget<vmux_profile::ActiveProfile>,
            &ProfileId,
            &crate::provider::NativeContext,
        ),
        (With<CleanupOperation>, Without<Dispatched>),
    >,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    sessions: Query<&SessionId, With<Session>>,
    providers: crate::provider::Entries,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    let active_context = crate::provider::NativeContext::capture(
        current.as_ref().map(|profile| profile.entity),
        current.as_ref().map(|profile| &profile.profile.0),
        current.as_ref().map(|profile| &profile.directories.0),
    );
    for (entity, target, source, session, kind, id, profile, profile_id, context) in &operations {
        let target_ok = if let (Some(target), Some(session)) = (target, session) {
            sessions.get(target.entity()) == Ok(session)
        } else if let (Some(target), Some(source), Some(kind), Some(id)) =
            (target, source, kind, id)
        {
            providers.record(target.entity()).is_some_and(|record| {
                record.source == vmux_ecs::EntityTargetOps(*source).entity()
                    && record.kind == kind
                    && record.id == id
            })
        } else {
            false
        };
        let profile_ok = *context == active_context
            && current.as_ref().is_some_and(|p| {
                p.entity == vmux_ecs::EntityTargetOps(*profile).entity()
                    && p.profile.0.id() == profile_id.0
            });
        if !target_ok || !profile_ok {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        }
        let request = if let Some(session) = session {
            crate::CleanupRequest {
                sessions: vec![session.clone()],
                providers: Vec::new(),
            }
        } else if let (Some(kind), Some(id)) = (kind, id) {
            crate::CleanupRequest {
                sessions: Vec::new(),
                providers: vec![ProviderSessionKey::new(kind.clone(), id.clone())],
            }
        } else {
            continue;
        };
        commands.write_message(request);
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}

fn restore(
    operations: Populated<
        (
            Entity,
            &EntityTarget<crate::ProviderSessionTombstone>,
            &ProviderKind,
            &ProviderSessionId,
            &EntityTarget<vmux_profile::ActiveProfile>,
            &ProfileId,
            &crate::provider::NativeContext,
        ),
        (With<RestoreOperation>, Without<Dispatched>),
    >,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    tombstones: Query<(&ProviderKind, &ProviderSessionId), With<crate::ProviderSessionTombstone>>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    let active_context = crate::provider::NativeContext::capture(
        current.as_ref().map(|profile| profile.entity),
        current.as_ref().map(|profile| &profile.profile.0),
        current.as_ref().map(|profile| &profile.directories.0),
    );
    for (entity, target, kind, id, profile, profile_id, context) in &operations {
        let profile_ok = *context == active_context
            && current.as_ref().is_some_and(|p| {
                p.entity == vmux_ecs::EntityTargetOps(*profile).entity()
                    && p.profile.0.id() == profile_id.0
            });
        if tombstones.get(vmux_ecs::EntityTargetOps(*target).entity()) != Ok((kind, id))
            || !profile_ok
        {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        }
        commands.write_message(ProviderSessionRestoreRequest {
            keys: vec![ProviderSessionKey::new(kind.clone(), id.clone())],
        });
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}
