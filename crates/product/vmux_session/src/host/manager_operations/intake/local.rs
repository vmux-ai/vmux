use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationRetained, OperationState, OperationTarget, PageMetadata,
};

use super::super::super::catalog::{SessionManagerView, SessionScopeView};
use super::super::super::manager::Project;
use super::super::super::session::SessionView;
use super::super::{
    ArchiveOperation, CleanupOperation, PresentationExpired, PresentationUntil, RestoreOperation,
    Sequence, StageOperation,
};
use crate::catalog::CatalogSources;
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted, SessionsStageChange};
use crate::provider::NativeContext;
use crate::{
    ProviderKind, ProviderSessionId, Route, Session, SessionDuplicate, SessionId, Stage,
    StageDefinition, StageId,
};

pub(super) struct LocalIntakePlugin;

impl Plugin for LocalIntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(stage)
            .add_observer(archive)
            .add_observer(commit_archive)
            .add_observer(cleanup)
            .add_observer(restore);
    }
}

#[derive(Event)]
struct CommitLocalArchive {
    page: Entity,
    archived: bool,
    bulk: bool,
    targets: Vec<(
        Entity,
        SessionId,
        Option<ProviderKind>,
        Option<ProviderSessionId>,
    )>,
    profile_entity: Entity,
    profile_id: vmux_contract::ProfileId,
    context: NativeContext,
}

fn stage(
    event: On<vmux_ecs::UiEvent<SessionsStageChange>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<(
        Option<&NativeContext>,
        Option<(
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        )>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    definitions: Query<&StageId, With<StageDefinition>>,
    sessions: Query<
        (Entity, &SessionId, &vmux_ecs::Cwd, Option<&Stage>),
        (With<Session>, Without<SessionDuplicate>),
    >,
    stage_ops: Query<(
        &OperationTarget,
        &StageOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (profile_entity, profile_id) = (
        current.entity,
        vmux_contract::ProfileId(current.profile.0.id().to_string()),
    );
    let context = NativeContext::capture(
        Some(current.entity),
        Some(&current.profile.0),
        Some(&current.directories.0),
    );
    if !definitions.iter().any(|s| s.0 == event.payload.stage) {
        return;
    }
    let Some((entity, id, cwd, stage)) = sessions.iter().find(|(_, s, ..)| s.0 == event.payload.id)
    else {
        return;
    };
    let Ok((vctx, binding, is_mgr, is_chat, page, scope)) = views.get(event.page) else {
        return;
    };
    if vctx.is_some_and(|c| *c != context)
        || binding.is_some_and(|(t, pid)| {
            profile_entity != vmux_ecs::EntityTargetOps(*t).entity() || profile_id.0 != pid.0
        })
        || (binding.is_none() && is_mgr)
        || !(is_mgr
            || (is_chat
                && page.is_some_and(
                    |p| matches!(Route::parse(&p.url), Some(Route::Session(s)) if s == *id),
                ))
            || scope.is_some_and(|s| !cwd.0.as_os_str().is_empty() && cwd.0.starts_with(&s.0)))
    {
        return;
    }
    let latest = stage_ops
        .iter()
        .filter(|(owner, _, _, state)| {
            owner.entity() == entity
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .max_by_key(|(_, _, order, _)| order.0)
        .map(|(_, op, _, _)| &op.stage);
    if latest
        .or(stage.map(|s| &s.0))
        .is_some_and(|s| s.0 == event.payload.stage)
    {
        return;
    }
    let Some(next) = sequence.0.checked_add(1) else {
        return;
    };
    sequence.0 = next;
    commands.spawn((
        StageOperation {
            stage: StageId(event.payload.stage.clone()),
            source_updated_at: 0,
        },
        OperationBundle::named("session.stage"),
        OperationRetained,
        vmux_ecs::Order(next),
        OperationTarget::new(entity),
        id.clone(),
        EntityTarget::<vmux_profile::ActiveProfile>::new(profile_entity),
        profile_id,
        context,
    ));
}

fn archive(
    event: On<vmux_ecs::UiEvent<SessionsArchive>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<(
        Option<&NativeContext>,
        Option<(
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        )>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &vmux_ecs::Cwd,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (profile_entity, profile_id) = (
        current.entity,
        vmux_contract::ProfileId(current.profile.0.id().to_string()),
    );
    let context = NativeContext::capture(
        Some(current.entity),
        Some(&current.profile.0),
        Some(&current.directories.0),
    );
    let Ok((vctx, binding, is_mgr, is_chat, page, scope)) = views.get(event.page) else {
        return;
    };
    if vctx.is_some_and(|c| *c != context)
        || binding.is_some_and(|(t, pid)| {
            profile_entity != vmux_ecs::EntityTargetOps(*t).entity() || profile_id.0 != pid.0
        })
        || (binding.is_none() && is_mgr)
    {
        return;
    }
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for id in &event.payload.ids {
        if !seen.insert(id) {
            continue;
        }
        let Some((entity, sid, cwd, kind, provider_id)) =
            sessions.iter().find(|(_, s, ..)| s.0 == *id)
        else {
            continue;
        };
        let allowed = is_mgr
            || (is_chat
                && page.is_some_and(
                    |p| matches!(Route::parse(&p.url), Some(Route::Session(s)) if s == *sid),
                ))
            || scope.is_some_and(|s| !cwd.0.as_os_str().is_empty() && cwd.0.starts_with(&s.0));
        if allowed {
            targets.push((entity, sid.clone(), kind.cloned(), provider_id.cloned()));
        }
    }
    if !targets.is_empty() {
        commands.trigger(CommitLocalArchive {
            page: event.page,
            archived: event.payload.archived,
            bulk: event.payload.ids.len() > 1,
            targets,
            profile_entity,
            profile_id,
            context,
        });
    }
}

fn commit_archive(
    event: On<CommitLocalArchive>,
    snapshot: CatalogSources,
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
    let current = snapshot.snapshot();
    let current_archived = current
        .sessions
        .iter()
        .map(|row| (row.id.as_str(), row.archived_at > 0))
        .collect::<HashMap<_, _>>();
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    let accepted_at = vmux_ecs::UnixMillis::now().0;
    let deadline = if event.bulk {
        now
    } else {
        now + Duration::from_millis(200)
    };
    let mut spawned = false;
    for (entity, sid, kind, provider_id) in &event.targets {
        let Some(&archived) = current_archived.get(sid.0.as_str()) else {
            continue;
        };
        let current_flag = archive_ops
            .iter()
            .filter(|(owner, _, _, state)| {
                owner.entity() == *entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map_or(archived, |(_, op, _, _)| op.archived);
        if current_flag == event.archived {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let native = match (kind, provider_id) {
            (Some(kind), Some(id)) => snapshot.native_archive(kind, id),
            _ => false,
        };
        let mut operation = commands.spawn((
            ArchiveOperation {
                requester: event.page,
                archived: event.archived,
                accepted_at,
                native,
            },
            OperationBundle::named("session.archive"),
            OperationRetained,
            vmux_ecs::Order(next),
            OperationTarget::new(*entity),
            sid.clone(),
            EntityTarget::<vmux_profile::ActiveProfile>::new(event.profile_entity),
            event.profile_id.clone(),
            event.context.clone(),
            PresentationUntil(deadline),
        ));
        if event.bulk {
            operation.insert(PresentationExpired);
        }
        if let (Some(kind), Some(id)) = (kind, provider_id) {
            operation.insert((kind.clone(), id.clone()));
        }
        spawned = true;
    }
    if spawned {
        commands.trigger(Project { entity: event.page });
    }
}

fn cleanup(
    event: On<vmux_ecs::UiEvent<SessionsCleanup>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<(
        Option<&NativeContext>,
        Option<(
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        )>,
        Has<SessionManagerView>,
        Has<SessionView>,
        Option<&PageMetadata>,
        Option<&SessionScopeView>,
    )>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &vmux_ecs::Cwd,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    pending: Query<(&OperationTarget, &OperationState), With<CleanupOperation>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (profile_entity, profile_id) = (
        current.entity,
        vmux_contract::ProfileId(current.profile.0.id().to_string()),
    );
    let context = NativeContext::capture(
        Some(current.entity),
        Some(&current.profile.0),
        Some(&current.directories.0),
    );
    let Ok((vctx, binding, is_mgr, is_chat, page, scope)) = views.get(event.page) else {
        return;
    };
    if vctx.is_some_and(|c| *c != context)
        || binding.is_some_and(|(t, pid)| {
            profile_entity != vmux_ecs::EntityTargetOps(*t).entity() || profile_id.0 != pid.0
        })
        || (binding.is_none() && is_mgr)
    {
        return;
    }
    let mut seen = HashSet::new();
    for id in &event.payload.ids {
        if !seen.insert(id) {
            continue;
        }
        let Some((entity, sid, cwd, kind, provider_id)) =
            sessions.iter().find(|(_, s, ..)| s.0 == *id)
        else {
            continue;
        };
        let allowed = is_mgr
            || (is_chat
                && page.is_some_and(
                    |p| matches!(Route::parse(&p.url), Some(Route::Session(s)) if s == *sid),
                ))
            || scope.is_some_and(|s| !cwd.0.as_os_str().is_empty() && cwd.0.starts_with(&s.0));
        if !allowed
            || pending.iter().any(|(target, state)| {
                target.entity() == entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
        {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        let mut operation = commands.spawn((
            CleanupOperation {
                requester: event.page,
            },
            OperationBundle::named("session.cleanup"),
            OperationRetained,
            vmux_ecs::Order(next),
            OperationTarget::new(entity),
            sid.clone(),
            EntityTarget::<vmux_profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
        ));
        if let (Some(kind), Some(id)) = (kind, provider_id) {
            operation.insert((kind.clone(), id.clone()));
        }
    }
}

fn restore(
    event: On<vmux_ecs::UiEvent<SessionsRestoreDeleted>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    views: Query<
        (
            Option<&NativeContext>,
            &EntityTarget<vmux_profile::ActiveProfile>,
            &vmux_contract::ProfileId,
        ),
        With<SessionManagerView>,
    >,
    tombstones: Query<
        (Entity, &ProviderKind, &ProviderSessionId),
        With<crate::ProviderSessionTombstone>,
    >,
    pending: Query<&EntityTarget<crate::ProviderSessionTombstone>, With<RestoreOperation>>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let (profile_entity, profile_id) = (
        current.entity,
        vmux_contract::ProfileId(current.profile.0.id().to_string()),
    );
    let context = NativeContext::capture(
        Some(current.entity),
        Some(&current.profile.0),
        Some(&current.directories.0),
    );
    let Ok((vctx, target, pid)) = views.get(event.page) else {
        return;
    };
    if vctx.is_some_and(|c| *c != context)
        || profile_entity != vmux_ecs::EntityTargetOps(*target).entity()
        || profile_id.0 != pid.0
    {
        return;
    }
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
            OperationBundle::named("session.restore"),
            OperationRetained,
            EntityTarget::<crate::ProviderSessionTombstone>::new(entity),
            kind.clone(),
            id.clone(),
            EntityTarget::<vmux_profile::ActiveProfile>::new(profile_entity),
            profile_id.clone(),
            context.clone(),
        ));
    }
}
