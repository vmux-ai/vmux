use std::time::{Duration, Instant};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationPolicy, OperationRetained, OperationState,
    OperationTarget,
};

use super::super::catalog::{CatalogEntities, CatalogViews};
use super::{
    ArchiveOperation, CleanupOperation, PresentationExpired, PresentationUntil, RestoreOperation,
    Sequence, StageOperation,
};
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted, SessionsStageChange};
use crate::{ProviderKind, ProviderSessionId, Session, Stage, StageId};

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(stage_local)
            .add_observer(stage_provider)
            .add_observer(archive_local)
            .add_observer(archive_provider)
            .add_observer(cleanup_local)
            .add_observer(cleanup_provider)
            .add_observer(restore);
    }
}

fn stage_local(
    event: On<vmux_ecs::UiEvent<SessionsStageChange>>,
    views: CatalogViews,
    entities: CatalogEntities,
    current_stages: Query<&Stage, With<Session>>,
    stage_ops: Query<(
        &OperationTarget,
        &StageOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    if entities.stage(&event.payload.stage).is_none() {
        return;
    }
    let Some(local) = entities.local(&event.payload.id) else {
        return;
    };
    if !views.can_mutate(event.page, Some(local.id), &local.cwd.0) {
        return;
    }
    let latest = stage_ops
        .iter()
        .filter(|(owner, _, _, state)| {
            owner.entity() == local.entity
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .max_by_key(|(_, _, order, _)| order.0)
        .map(|(_, op, _, _)| &op.stage);
    let current = latest.or_else(|| current_stages.get(local.entity).ok().map(|s| &s.0));
    if current.is_some_and(|stage| stage.0 == event.payload.stage) {
        return;
    }
    let Some(next) = sequence.0.checked_add(1) else {
        return;
    };
    sequence.0 = next;
    let order = vmux_ecs::Order(next);
    commands.spawn((
        StageOperation {
            stage: StageId(event.payload.stage.clone()),
            source_updated_at: 0,
        },
        OperationBundle::try_new("session.stage").unwrap(),
        OperationRetained,
        order,
        OperationTarget::new(local.entity),
        local.id.clone(),
        EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
        profile_id.clone(),
        context.clone(),
    ));
}

fn stage_provider(
    event: On<vmux_ecs::UiEvent<SessionsStageChange>>,
    views: CatalogViews,
    entities: CatalogEntities,
    snapshot: crate::catalog::CatalogSources,
    stage_ops: Query<(
        &OperationTarget,
        &StageOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    if entities.local(&event.payload.id).is_some() {
        return;
    }
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    if entities.stage(&event.payload.stage).is_none() {
        return;
    }
    let Some(provider) = entities.provider(&event.payload.id) else {
        return;
    };
    if !views.can_mutate(event.page, None, &provider.cwd.0) {
        return;
    }
    let current = snapshot.snapshot();
    let Some(row) = current
        .sessions
        .iter()
        .find(|row| row.id == event.payload.id)
    else {
        return;
    };
    let stage = stage_ops
        .iter()
        .filter(|(owner, _, _, state)| {
            owner.entity() == provider.entity
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .max_by_key(|(_, _, order, _)| order.0)
        .map_or(row.stage.as_str(), |(_, op, _, _)| op.stage.0.as_str());
    if stage == event.payload.stage {
        return;
    }
    let Some(next) = sequence.0.checked_add(1) else {
        return;
    };
    sequence.0 = next;
    let order = vmux_ecs::Order(next);
    commands.spawn((
        StageOperation {
            stage: StageId(event.payload.stage.clone()),
            source_updated_at: provider.source_updated_at(),
        },
        OperationBundle::try_new("session.stage").unwrap(),
        OperationPolicy::SupersedePrevious,
        OperationRetained,
        order,
        OperationTarget::new(provider.entity),
        provider.kind.clone(),
        provider.id.clone(),
        EntityTarget::<crate::provider::Source>::new(provider.source),
        EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
        profile_id.clone(),
        context.clone(),
    ));
}

fn archive_local(
    event: On<vmux_ecs::UiEvent<SessionsArchive>>,
    views: CatalogViews,
    entities: CatalogEntities,
    snapshot: crate::catalog::CatalogSources,
    archive_ops: Query<(
        &OperationTarget,
        &ArchiveOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    clock: Option<Res<Clock>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    let current = snapshot.snapshot();
    let current_archived = current
        .sessions
        .iter()
        .map(|row| (row.id.as_str(), row.archived_at > 0))
        .collect::<std::collections::HashMap<_, _>>();
    let bulk = event.payload.ids.len() > 1;
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let accepted_at = vmux_ecs::UnixMillis::now().0;
    let deadline = if bulk {
        now
    } else {
        now + Duration::from_millis(200)
    };
    let mut seen = std::collections::HashSet::new();
    let mut spawned = false;
    for id in &event.payload.ids {
        if !seen.insert(id) {
            continue;
        }
        let Some(local) = entities.local(id) else {
            continue;
        };
        if !views.can_mutate(event.page, Some(local.id), &local.cwd.0) {
            continue;
        }
        let Some(&archived) = current_archived.get(id.as_str()) else {
            continue;
        };
        let current_flag = archive_ops
            .iter()
            .filter(|(owner, _, _, state)| {
                owner.entity() == local.entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map_or(archived, |(_, op, _, _)| op.archived);
        if current_flag == event.payload.archived {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let order = vmux_ecs::Order(next);
        let native = match (local.kind, local.provider_id) {
            (Some(kind), Some(id)) => snapshot.native_archive(kind, id),
            _ => false,
        };
        let mut operation = commands.spawn((
            ArchiveOperation {
                requester: event.page,
                archived: event.payload.archived,
                accepted_at,
                native,
            },
            OperationBundle::try_new("session.archive").unwrap(),
            OperationRetained,
            order,
            OperationTarget::new(local.entity),
            local.id.clone(),
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
            PresentationUntil(deadline),
        ));
        if bulk {
            operation.insert(PresentationExpired);
        }
        if let (Some(kind), Some(id)) = (local.kind, local.provider_id) {
            operation.insert((kind.clone(), id.clone()));
        }
        spawned = true;
    }
    if spawned {
        commands.trigger(super::super::manager::Project { entity: event.page });
    }
}

fn archive_provider(
    event: On<vmux_ecs::UiEvent<SessionsArchive>>,
    views: CatalogViews,
    entities: CatalogEntities,
    snapshot: crate::catalog::CatalogSources,
    archive_ops: Query<(
        &OperationTarget,
        &ArchiveOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    clock: Option<Res<Clock>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    let current = snapshot.snapshot();
    let current_archived = current
        .sessions
        .iter()
        .map(|row| (row.id.as_str(), row.archived_at > 0))
        .collect::<std::collections::HashMap<_, _>>();
    let bulk = event.payload.ids.len() > 1;
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let accepted_at = vmux_ecs::UnixMillis::now().0;
    let deadline = if bulk {
        now
    } else {
        now + Duration::from_millis(200)
    };
    let mut seen = std::collections::HashSet::new();
    let mut spawned = false;
    for id in &event.payload.ids {
        if !seen.insert(id) || entities.local(id).is_some() {
            continue;
        }
        let Some(provider) = entities.provider(id) else {
            continue;
        };
        if !views.can_mutate(event.page, None, &provider.cwd.0) {
            continue;
        }
        let Some(&archived) = current_archived.get(id.as_str()) else {
            continue;
        };
        let current_flag = archive_ops
            .iter()
            .filter(|(owner, _, _, state)| {
                owner.entity() == provider.entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map_or(archived, |(_, op, _, _)| op.archived);
        if current_flag == event.payload.archived {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let order = vmux_ecs::Order(next);
        let mut operation = commands.spawn((
            ArchiveOperation {
                requester: event.page,
                archived: event.payload.archived,
                accepted_at,
                native: provider.archive_observed_at.is_some(),
            },
            OperationBundle::try_new("session.archive").unwrap(),
            OperationRetained,
            order,
            OperationTarget::new(provider.entity),
            provider.kind.clone(),
            provider.id.clone(),
            EntityTarget::<crate::provider::Source>::new(provider.source),
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
            PresentationUntil(deadline),
        ));
        if bulk {
            operation.insert(PresentationExpired);
        }
        spawned = true;
    }
    if spawned {
        commands.trigger(super::super::manager::Project { entity: event.page });
    }
}

fn cleanup_local(
    event: On<vmux_ecs::UiEvent<SessionsCleanup>>,
    views: CatalogViews,
    entities: CatalogEntities,
    pending: Query<(&OperationTarget, &OperationState), With<CleanupOperation>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    let mut seen = std::collections::HashSet::new();
    for id in &event.payload.ids {
        if !seen.insert(id) {
            continue;
        }
        let Some(local) = entities.local(id) else {
            continue;
        };
        if !views.can_mutate(event.page, Some(local.id), &local.cwd.0)
            || pending.iter().any(|(target, state)| {
                target.entity() == local.entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
        {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let order = vmux_ecs::Order(next);
        let mut operation = commands.spawn((
            CleanupOperation {
                requester: event.page,
            },
            OperationBundle::try_new("session.cleanup").unwrap(),
            OperationRetained,
            order,
            OperationTarget::new(local.entity),
            local.id.clone(),
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
        ));
        if let (Some(kind), Some(id)) = (local.kind, local.provider_id) {
            operation.insert((kind.clone(), id.clone()));
        }
    }
}

fn cleanup_provider(
    event: On<vmux_ecs::UiEvent<SessionsCleanup>>,
    views: CatalogViews,
    entities: CatalogEntities,
    snapshot: crate::catalog::CatalogSources,
    pending: Query<(&OperationTarget, &OperationState), With<CleanupOperation>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    let current = snapshot.snapshot();
    let mut seen = std::collections::HashSet::new();
    for id in &event.payload.ids {
        if !seen.insert(id) || entities.local(id).is_some() {
            continue;
        }
        let Some(provider) = entities.provider(id) else {
            continue;
        };
        if !current.sessions.iter().any(|row| row.id == *id)
            || !views.can_mutate(event.page, None, &provider.cwd.0)
            || pending.iter().any(|(target, state)| {
                target.entity() == provider.entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
        {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let order = vmux_ecs::Order(next);
        commands.spawn((
            CleanupOperation {
                requester: event.page,
            },
            OperationBundle::try_new("session.cleanup").unwrap(),
            OperationRetained,
            order,
            OperationTarget::new(provider.entity),
            provider.kind.clone(),
            provider.id.clone(),
            EntityTarget::<crate::provider::Source>::new(provider.source),
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
        ));
    }
}

fn restore(
    event: On<vmux_ecs::UiEvent<SessionsRestoreDeleted>>,
    views: CatalogViews,
    tombstones: Query<
        (Entity, &ProviderKind, &ProviderSessionId),
        With<crate::ProviderSessionTombstone>,
    >,
    pending: Query<&EntityTarget<crate::ProviderSessionTombstone>, With<RestoreOperation>>,
    mut commands: Commands,
) {
    if !views.manager_contains(event.page)
        || !views.can_mutate(event.page, None, std::path::Path::new(""))
    {
        return;
    }
    let Some((profile_entity, profile_id, context)) = views.context() else {
        return;
    };
    for (entity, kind, id) in &tombstones {
        if !event
            .payload
            .sessions
            .iter()
            .any(|key| key.kind == kind.0 && key.sid == id.0)
            || pending
                .iter()
                .any(|target| vmux_ecs::EntityTargetOps(*target).entity() == entity)
        {
            continue;
        }
        commands.spawn((
            RestoreOperation,
            OperationBundle::try_new("session.restore").unwrap(),
            OperationRetained,
            EntityTarget::<crate::ProviderSessionTombstone>::new(entity),
            kind.clone(),
            id.clone(),
            EntityTarget::<vmux_ecs::profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
        ));
    }
}
