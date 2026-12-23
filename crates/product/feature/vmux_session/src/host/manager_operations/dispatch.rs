use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationRetained, OperationState, OperationTarget, ProfileId, Uuid};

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

#[derive(bevy_ecs::system::SystemParam)]
struct Accepted<'w, 's> {
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
    contexts: Query<'w, 's, &'static crate::provider::NativeContext>,
    sessions: Query<'w, 's, &'static SessionId, With<Session>>,
    providers: crate::provider::Entries<'w, 's>,
}

impl Accepted<'_, '_> {
    fn profile(
        &self,
        entity: Entity,
        target: &EntityTarget<vmux_ecs::profile::ActiveProfile>,
        id: &ProfileId,
    ) -> bool {
        self.contexts.get(entity).is_ok_and(|context| {
            *context
                == crate::provider::NativeContext::capture(
                    self.profile.entity(),
                    self.profile.profile(),
                    self.profile.paths(),
                )
        }) && self.profile.entity() == Some(vmux_ecs::EntityTargetOps(*target).entity())
            && self
                .profile
                .profile()
                .is_some_and(|profile| profile.id() == id.0)
    }
    fn session(&self, target: &OperationTarget, id: &SessionId) -> bool {
        self.sessions.get(target.entity()) == Ok(id)
    }
    fn provider(
        &self,
        target: &OperationTarget,
        source: &EntityTarget<crate::provider::Source>,
        kind: &ProviderKind,
        id: &ProviderSessionId,
    ) -> bool {
        self.providers
            .record(target.entity())
            .is_some_and(|record| {
                record.source == vmux_ecs::EntityTargetOps(*source).entity()
                    && record.kind == kind
                    && record.id == id
            })
    }
}

type PendingStage<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static StageOperation,
        &'static OperationState,
        &'static Uuid,
        &'static EntityTarget<vmux_ecs::profile::ActiveProfile>,
        &'static ProfileId,
        &'static vmux_ecs::Order,
        Option<&'static OperationTarget>,
        Option<&'static SessionId>,
        Option<&'static EntityTarget<crate::provider::Source>>,
        Option<&'static ProviderKind>,
        Option<&'static ProviderSessionId>,
    ),
    Without<Dispatched>,
>;

fn stage(
    operations: PendingStage,
    accepted: Accepted,
    mut local: MessageWriter<crate::mutation::Request>,
    mut providers: MessageWriter<ProviderStageChangeRequest>,
    mut commands: Commands,
) {
    let mut ordered = operations.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(entity, _, _, _, _, _, order, ..)| (order.0, *entity));
    for (
        entity,
        operation,
        state,
        uuid,
        profile,
        profile_id,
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
        if !accepted.profile(entity, profile, profile_id) {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        }
        if let Some(id) = id {
            if !accepted.session(target, id) {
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
            local.write(request);
        } else if let (Some(source), Some(kind), Some(id)) = (source, kind, provider_id) {
            if !accepted.provider(target, source, kind, id) {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled))
                    .remove::<OperationRetained>();
                continue;
            }
            providers.write(ProviderStageChangeRequest {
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

type PendingArchive<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ArchiveOperation,
        &'static Uuid,
        &'static EntityTarget<vmux_ecs::profile::ActiveProfile>,
        &'static ProfileId,
        &'static vmux_ecs::Order,
        Option<&'static OperationTarget>,
        Option<&'static SessionId>,
        Option<&'static EntityTarget<crate::provider::Source>>,
        Option<&'static ProviderKind>,
        Option<&'static ProviderSessionId>,
    ),
    Without<Dispatched>,
>;

fn archive(
    operations: PendingArchive,
    accepted: Accepted,
    mut local: MessageWriter<crate::mutation::Request>,
    mut providers: MessageWriter<ProviderArchiveRequest>,
    mut commands: Commands,
) {
    let mut ordered = operations.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(entity, _, _, _, _, order, ..)| (order.0, *entity));
    for (
        entity,
        operation,
        uuid,
        profile,
        profile_id,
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
        if !accepted.profile(entity, profile, profile_id) {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled));
            continue;
        }
        if let Some(id) = id {
            if !accepted.session(target, id) {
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
            local.write(request);
        } else if let (Some(source), Some(kind), Some(id)) = (source, kind, provider_id) {
            if !accepted.provider(target, source, kind, id) {
                commands
                    .entity(entity)
                    .insert((Dispatched, OperationState::Canceled));
                continue;
            }
        } else {
            continue;
        }
        if let (Some(kind), Some(id)) = (kind, provider_id) {
            providers.write(ProviderArchiveRequest {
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
    operations: Query<
        (
            Entity,
            Option<&OperationTarget>,
            Option<&EntityTarget<crate::provider::Source>>,
            Option<&SessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            &EntityTarget<vmux_ecs::profile::ActiveProfile>,
            &ProfileId,
        ),
        (With<CleanupOperation>, Without<Dispatched>),
    >,
    accepted: Accepted,
    mut requests: MessageWriter<crate::CleanupRequest>,
    mut commands: Commands,
) {
    for (entity, target, source, session, kind, id, profile, profile_id) in &operations {
        let current = if target.is_none() {
            false
        } else if let (Some(target), Some(session)) = (target, session) {
            accepted.session(target, session)
        } else if let (Some(target), Some(source), Some(kind), Some(id)) =
            (target, source, kind, id)
        {
            accepted.provider(target, source, kind, id)
        } else {
            false
        };
        if !current || !accepted.profile(entity, profile, profile_id) {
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
        requests.write(request);
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}

fn restore(
    operations: Query<
        (
            Entity,
            &EntityTarget<crate::ProviderSessionTombstone>,
            &ProviderKind,
            &ProviderSessionId,
            &EntityTarget<vmux_ecs::profile::ActiveProfile>,
            &ProfileId,
        ),
        (With<RestoreOperation>, Without<Dispatched>),
    >,
    accepted: Accepted,
    tombstones: Query<(&ProviderKind, &ProviderSessionId), With<crate::ProviderSessionTombstone>>,
    mut requests: MessageWriter<ProviderSessionRestoreRequest>,
    mut commands: Commands,
) {
    for (entity, target, kind, id, profile, profile_id) in &operations {
        if tombstones.get(vmux_ecs::EntityTargetOps(*target).entity()) != Ok((kind, id))
            || !accepted.profile(entity, profile, profile_id)
        {
            commands
                .entity(entity)
                .insert((Dispatched, OperationState::Canceled))
                .remove::<OperationRetained>();
            continue;
        }
        requests.write(ProviderSessionRestoreRequest {
            keys: vec![ProviderSessionKey::new(kind.clone(), id.clone())],
        });
        commands
            .entity(entity)
            .insert((Dispatched, OperationState::Running));
    }
}
