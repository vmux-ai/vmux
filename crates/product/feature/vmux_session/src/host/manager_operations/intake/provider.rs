use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationPolicy, OperationRetained, OperationState,
    OperationTarget,
};

use super::super::super::catalog::{SessionManagerView, SessionScopeView};
use super::super::super::manager::Project;
use super::super::{
    ArchiveOperation, CleanupOperation, PresentationExpired, PresentationUntil, Sequence,
    StageOperation,
};
use crate::catalog::CatalogSources;
use crate::event::{SessionsArchive, SessionsCleanup, SessionsStageChange};
use crate::provider::{Entries, NativeContext, Source};
use crate::{
    ProviderKind, ProviderSessionId, Session, SessionDuplicate, SessionId, StageDefinition, StageId,
};

pub(super) struct ProviderIntakePlugin;

impl Plugin for ProviderIntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(stage)
            .add_observer(commit_stage)
            .add_observer(archive)
            .add_observer(commit_archive)
            .add_observer(cleanup)
            .add_observer(commit_cleanup);
    }
}

#[derive(Event)]
struct CommitProviderStage {
    id: String,
    stage: String,
    entity: Entity,
    source: Entity,
    kind: ProviderKind,
    provider_id: ProviderSessionId,
    source_updated_at: i64,
    profile_entity: Entity,
    profile_id: vmux_contract::ProfileId,
    context: NativeContext,
}

#[derive(Event)]
pub(super) struct CommitProviderArchive {
    page: Entity,
    archived: bool,
    bulk: bool,
    targets: Vec<(
        String,
        Entity,
        Entity,
        ProviderKind,
        ProviderSessionId,
        bool,
    )>,
    profile_entity: Entity,
    profile_id: vmux_contract::ProfileId,
    context: NativeContext,
}

#[derive(Event)]
pub(super) struct CommitProviderCleanup {
    page: Entity,
    targets: Vec<(String, Entity, Entity, ProviderKind, ProviderSessionId)>,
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
        Option<&SessionScopeView>,
    )>,
    definitions: Query<&StageId, With<StageDefinition>>,
    sessions: Query<&SessionId, (With<Session>, Without<SessionDuplicate>)>,
    providers: Entries,
    mut commands: Commands,
) {
    if sessions.iter().any(|s| s.0 == event.payload.id) {
        return;
    }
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
    let Some(provider) = providers
        .from_catalog(&event.payload.id)
        .filter(|r| providers.selected().contains(&r.entity))
    else {
        return;
    };
    let Ok((vctx, binding, is_mgr, scope)) = views.get(event.page) else {
        return;
    };
    if vctx.is_some_and(|c| *c != context)
        || binding.is_some_and(|(t, pid)| {
            profile_entity != vmux_ecs::EntityTargetOps(*t).entity() || profile_id.0 != pid.0
        })
        || (binding.is_none() && is_mgr)
        || !(is_mgr
            || scope.is_some_and(|s| {
                !provider.cwd.0.as_os_str().is_empty() && provider.cwd.0.starts_with(&s.0)
            }))
    {
        return;
    }
    commands.trigger(CommitProviderStage {
        id: event.payload.id.clone(),
        stage: event.payload.stage.clone(),
        entity: provider.entity,
        source: provider.source,
        kind: provider.kind.clone(),
        provider_id: provider.id.clone(),
        source_updated_at: provider.source_updated_at(),
        profile_entity,
        profile_id,
        context,
    });
}

fn commit_stage(
    event: On<CommitProviderStage>,
    snapshot: CatalogSources,
    stage_ops: Query<(
        &OperationTarget,
        &StageOperation,
        &vmux_ecs::Order,
        &OperationState,
    )>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let current = snapshot.snapshot();
    let Some(row) = current.sessions.iter().find(|row| row.id == event.id) else {
        return;
    };
    let stage = stage_ops
        .iter()
        .filter(|(owner, _, _, state)| {
            owner.entity() == event.entity
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .max_by_key(|(_, _, order, _)| order.0)
        .map_or(row.stage.as_str(), |(_, op, _, _)| op.stage.0.as_str());
    if stage == event.stage {
        return;
    }
    let Some(next) = sequence.0.checked_add(1) else {
        return;
    };
    sequence.0 = next;
    commands.spawn((
        StageOperation {
            stage: StageId(event.stage.clone()),
            source_updated_at: event.source_updated_at,
        },
        OperationBundle::named("session.stage"),
        OperationPolicy::SupersedePrevious,
        OperationRetained,
        vmux_ecs::Order(next),
        OperationTarget::new(event.entity),
        event.kind.clone(),
        event.provider_id.clone(),
        EntityTarget::<Source>::new(event.source),
        EntityTarget::<vmux_profile::ActiveProfile>::new(event.profile_entity),
        event.profile_id.clone(),
        event.context.clone(),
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
        Option<&SessionScopeView>,
    )>,
    sessions: Query<&SessionId, (With<Session>, Without<SessionDuplicate>)>,
    providers: Entries,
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
    let Ok((vctx, binding, is_mgr, scope)) = views.get(event.page) else {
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
        if !seen.insert(id) || sessions.iter().any(|s| s.0 == *id) {
            continue;
        }
        let Some(provider) = providers
            .from_catalog(id)
            .filter(|r| providers.selected().contains(&r.entity))
        else {
            continue;
        };
        if is_mgr
            || scope.is_some_and(|s| {
                !provider.cwd.0.as_os_str().is_empty() && provider.cwd.0.starts_with(&s.0)
            })
        {
            targets.push((
                id.clone(),
                provider.entity,
                provider.source,
                provider.kind.clone(),
                provider.id.clone(),
                provider.archive_observed_at.is_some(),
            ));
        }
    }
    if !targets.is_empty() {
        commands.trigger(CommitProviderArchive {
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
    event: On<CommitProviderArchive>,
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
    for (id, entity, source, kind, provider_id, native) in &event.targets {
        let Some(&archived) = current_archived.get(id.as_str()) else {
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
        let mut operation = commands.spawn((
            ArchiveOperation {
                requester: event.page,
                archived: event.archived,
                accepted_at,
                native: *native,
            },
            OperationBundle::named("session.archive"),
            OperationRetained,
            vmux_ecs::Order(next),
            OperationTarget::new(*entity),
            kind.clone(),
            provider_id.clone(),
            EntityTarget::<Source>::new(*source),
            EntityTarget::<vmux_profile::ActiveProfile>::new(event.profile_entity),
            event.profile_id.clone(),
            event.context.clone(),
            PresentationUntil(deadline),
        ));
        if event.bulk {
            operation.insert(PresentationExpired);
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
        Option<&SessionScopeView>,
    )>,
    sessions: Query<&SessionId, (With<Session>, Without<SessionDuplicate>)>,
    providers: Entries,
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
    let Ok((vctx, binding, is_mgr, scope)) = views.get(event.page) else {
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
        if !seen.insert(id) || sessions.iter().any(|s| s.0 == *id) {
            continue;
        }
        let Some(provider) = providers
            .from_catalog(id)
            .filter(|r| providers.selected().contains(&r.entity))
        else {
            continue;
        };
        if is_mgr
            || scope.is_some_and(|s| {
                !provider.cwd.0.as_os_str().is_empty() && provider.cwd.0.starts_with(&s.0)
            })
        {
            targets.push((
                id.clone(),
                provider.entity,
                provider.source,
                provider.kind.clone(),
                provider.id.clone(),
            ));
        }
    }
    if !targets.is_empty() {
        commands.trigger(CommitProviderCleanup {
            page: event.page,
            targets,
            profile_entity,
            profile_id,
            context,
        });
    }
}

fn commit_cleanup(
    event: On<CommitProviderCleanup>,
    snapshot: CatalogSources,
    pending: Query<(&OperationTarget, &OperationState), With<CleanupOperation>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let current = snapshot.snapshot();
    for (id, entity, source, kind, provider_id) in &event.targets {
        if !current.sessions.iter().any(|row| row.id == *id)
            || pending.iter().any(|(target, state)| {
                target.entity() == *entity
                    && matches!(state, OperationState::Pending | OperationState::Running)
            })
        {
            continue;
        }
        let Some(next) = sequence.0.checked_add(1) else {
            continue;
        };
        sequence.0 = next;
        commands.spawn((
            CleanupOperation {
                requester: event.page,
            },
            OperationBundle::named("session.cleanup"),
            OperationRetained,
            vmux_ecs::Order(next),
            OperationTarget::new(*entity),
            kind.clone(),
            provider_id.clone(),
            EntityTarget::<Source>::new(*source),
            EntityTarget::<vmux_profile::ActiveProfile>::new(event.profile_entity),
            event.profile_id.clone(),
            event.context.clone(),
        ));
    }
}
