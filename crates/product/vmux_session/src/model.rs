#[cfg(host)]
use std::collections::{HashMap, HashSet};

#[cfg(host)]
use bevy_app::{App, Plugin, PostUpdate, Update};
#[cfg(host)]
use bevy_ecs::prelude::*;
#[cfg(host)]
use vmux_api::session::SessionId;
#[cfg(host)]
use vmux_contract::store::WorkspaceStoredPlugin;
#[cfg(host)]
use vmux_ecs::{
    ActivateRequest, ArchivedAt, EntityTarget, ExternalIdentityIndexSet, IdentityPlugin,
    LastActivatedAt,
};

#[cfg(host)]
use canonicalize::ProviderSessionCandidate;
#[cfg(host)]
pub(crate) use metadata::MetadataPlugin;
#[cfg(all(host, feature = "app"))]
pub(crate) use retention::ArchiveWritePending;
#[cfg(host)]
pub use retention::ProviderSessionTombstones;
#[cfg(host)]
use retention::RetentionPlugin;
#[cfg(host)]
use stage::Configuration;
#[cfg(host)]
pub(crate) use stage::StagePlugin;
pub use types::{
    AgentFamily, AgentId, ArchiveRequest, BackgroundWorkflow, Cleanup, CleanupRequest,
    CreateRequest, Created, DescriptionUpdateRequest, InitialPromptSubmitted, LiveViewPolicy,
    LiveViewPolicyOps, LocalTask, ProviderArchive, ProviderArchiveCompleted,
    ProviderArchiveRequest, ProviderArchiveWriteRequest, ProviderKind, ProviderSessionId,
    ProviderSessionKey, ProviderSessionRestoreRequest, ProviderSessionTombstone, ProviderStage,
    ProviderStageChangeRequest, RenameRequest, Session, SessionDuplicate, SessionMcpScope,
    SetupPending, SourceUpdatedAt, Stage, StageChangeRequest, StageChangedAt, StageDefinition,
    StageId,
};

#[cfg(host)]
use crate::{AgentConversationTitle, TitlePending};

#[cfg(host)]
mod canonicalize;
#[cfg(host)]
mod metadata;
#[cfg(host)]
mod retention;
#[cfg(host)]
mod stage;
#[cfg(all(test, host))]
mod tests;
mod types;

#[cfg(host)]
pub(crate) struct EntityPlugin;

#[cfg(host)]
impl Plugin for EntityPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            IdentityPlugin::<ProviderKind, ProviderSessionId, ProviderArchive>::default(),
            IdentityPlugin::<ProviderKind, ProviderSessionId, ProviderSessionTombstone>::default(),
            RetentionPlugin,
        ))
        .configure_sets(
            Update,
            (
                ExternalIdentityIndexSet::of::<ProviderKind, ProviderSessionId, ProviderArchive>()
                    .before(crate::mutation::ReceiveSet),
                ExternalIdentityIndexSet::of::<
                    ProviderKind,
                    ProviderSessionId,
                    ProviderSessionTombstone,
                >()
                .before(crate::mutation::ReceiveSet),
                (CreateSet, RetentionSet)
                    .chain()
                    .in_set(crate::mutation::ReceiveSet),
            ),
        )
        .add_plugins((
            WorkspaceStoredPlugin::<Session>::default(),
            WorkspaceStoredPlugin::<SetupPending>::default(),
            WorkspaceStoredPlugin::<SessionId>::default(),
            WorkspaceStoredPlugin::<AgentId>::default(),
            WorkspaceStoredPlugin::<ProviderStage>::default(),
            WorkspaceStoredPlugin::<ProviderArchive>::default(),
            WorkspaceStoredPlugin::<ProviderSessionTombstone>::default(),
            WorkspaceStoredPlugin::<SourceUpdatedAt>::default(),
        ))
        .add_plugins((
            WorkspaceStoredPlugin::<ProviderKind>::default(),
            WorkspaceStoredPlugin::<ProviderSessionId>::default(),
            WorkspaceStoredPlugin::<AgentConversationTitle>::default(),
            WorkspaceStoredPlugin::<TitlePending>::default(),
            WorkspaceStoredPlugin::<InitialPromptSubmitted>::default(),
            WorkspaceStoredPlugin::<SessionMcpScope>::default(),
            WorkspaceStoredPlugin::<LiveViewPolicy>::default(),
            WorkspaceStoredPlugin::<LocalTask>::default(),
        ))
        .init_resource::<CanonicalizationRevision>()
        .add_message::<CreateRequest>()
        .add_observer(activate)
        .add_systems(Update, create.in_set(CreateSet))
        .add_systems(
            PostUpdate,
            (
                track_canonicalization_removals,
                track_canonicalization_changes,
                canonicalize_provider_sessions,
                ApplyDeferred,
            )
                .chain()
                .in_set(CanonicalizeSet),
        );
    }
}

#[cfg(host)]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CreateSet;

#[cfg(host)]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct RetentionSet;

#[cfg(host)]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MutationSet;

#[cfg(host)]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CanonicalizeSet;

#[cfg(host)]
fn create(
    mut requests: PopulatedMessageReader<CreateRequest>,
    If(configuration): If<Single<&Configuration>>,
    imports: Query<
        (&SessionId, &vmux_ecs::Uuid, &vmux_ecs::OperationState),
        With<crate::provider::Import>,
    >,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        let lease = if let Some(operation) = request.operation {
            let Ok((id, uuid, state)) = imports.get(operation) else {
                continue;
            };
            if *id != request.id
                || !matches!(
                    state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            {
                continue;
            }
            Some((operation, uuid.0.clone()))
        } else {
            None
        };
        let now = vmux_ecs::UnixMillis::now().0;
        let mut mutation = crate::mutation::Request::from((
            request.id.clone(),
            crate::mutation::Mutation {
                creation: Some(crate::mutation::Creation {
                    name: request.name.clone(),
                    description: request.description.clone(),
                    cwd: request.cwd.clone(),
                    agent: request.agent.clone(),
                    stage: configuration.default_stage.clone(),
                    created_at: request.created_at.unwrap_or(now),
                    activated_at: request.activated_at.unwrap_or(now),
                    local: request.local,
                }),
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Create)
            },
        ));
        if let Some((operation, uuid)) = lease {
            mutation.lease = Some(operation);
            mutation.operation = uuid;
        } else if let Some(operation_id) = &request.operation_id {
            mutation.operation = operation_id.clone();
        }
        mutations.write(mutation);
    }
}

#[cfg(host)]
fn activate(
    trigger: On<ActivateRequest>,
    parents: Query<&ChildOf>,
    targets: Query<&EntityTarget<Session>>,
    mut sessions: Query<&mut LastActivatedAt, With<Session>>,
) {
    let mut current = trigger.event_target();
    loop {
        if let Ok(mut activated_at) = sessions.get_mut(current) {
            *activated_at = LastActivatedAt(vmux_ecs::UnixMillis::now().0);
            return;
        }
        if let Ok(target) = targets.get(current)
            && let Ok(mut activated_at) = sessions.get_mut(Entity::from(*target))
        {
            *activated_at = LastActivatedAt(vmux_ecs::UnixMillis::now().0);
            return;
        }
        let Ok(parent) = parents.get(current) else {
            return;
        };
        current = parent.parent();
    }
}

#[cfg(host)]
#[derive(Resource, Default)]
struct CanonicalizationRevision {
    current: u64,
    seen: u64,
}

#[cfg(host)]
fn track_canonicalization_removals(
    mut removed_sessions: RemovedComponents<Session>,
    mut removed_provider_kinds: RemovedComponents<ProviderKind>,
    mut removed_provider_ids: RemovedComponents<ProviderSessionId>,
    mut removed_activated_at: RemovedComponents<LastActivatedAt>,
    mut removed_stage_changed_at: RemovedComponents<StageChangedAt>,
    mut removed_archived_at: RemovedComponents<ArchivedAt>,
    mut revision: ResMut<CanonicalizationRevision>,
) {
    let mut changed = false;
    changed |= removed_sessions.read().count() > 0;
    changed |= removed_provider_kinds.read().count() > 0;
    changed |= removed_provider_ids.read().count() > 0;
    changed |= removed_activated_at.read().count() > 0;
    changed |= removed_stage_changed_at.read().count() > 0;
    changed |= removed_archived_at.read().count() > 0;
    if changed {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

#[cfg(host)]
fn track_canonicalization_changes(
    sessions: Query<
        (),
        (
            With<Session>,
            Or<(
                Added<Session>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
                Changed<LastActivatedAt>,
                Changed<StageChangedAt>,
                Changed<ArchivedAt>,
                Changed<crate::RunState>,
            )>,
        ),
    >,
    targets: Query<(), Or<(Added<EntityTarget<Session>>, Changed<EntityTarget<Session>>)>>,
    mut removed_run_state: RemovedComponents<crate::RunState>,
    mut removed_targets: RemovedComponents<EntityTarget<Session>>,
    mut revision: ResMut<CanonicalizationRevision>,
) {
    let mut changed = !sessions.is_empty() || !targets.is_empty();
    changed |= removed_run_state.read().count() > 0;
    changed |= removed_targets.read().count() > 0;
    if changed {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

#[cfg(host)]
fn canonicalize_provider_sessions(
    mut revision: ResMut<CanonicalizationRevision>,
    sessions: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            Option<&LastActivatedAt>,
            Option<&StageChangedAt>,
            Has<ArchivedAt>,
            Option<&crate::RunState>,
            Option<&SessionDuplicate>,
        ),
        With<Session>,
    >,
    duplicates: Query<(Entity, &SessionDuplicate), With<Session>>,
    targets: Query<&EntityTarget<Session>>,
    mut commands: Commands,
) {
    if revision.seen == revision.current {
        return;
    }
    revision.seen = revision.current;
    let targeted = targets
        .iter()
        .map(|target| Entity::from(*target))
        .collect::<HashSet<_>>();
    let mut groups = HashMap::<ProviderSessionKey, Vec<ProviderSessionCandidate>>::new();
    for (entity, kind, id, activated_at, stage_changed_at, archived, runtime, duplicate) in
        &sessions
    {
        if kind.0.is_empty() || id.0.is_empty() {
            continue;
        }
        groups
            .entry(ProviderSessionKey::from((kind, id)))
            .or_default()
            .push(ProviderSessionCandidate {
                entity,
                duplicate: duplicate.map(|duplicate| duplicate.0),
                archived,
                active: matches!(
                    runtime,
                    Some(crate::RunState::Streaming | crate::RunState::AwaitingApproval)
                ),
                targeted: targeted.contains(&entity),
                activated_at: activated_at.map(|value| value.0).unwrap_or_default(),
                stage_changed_at: stage_changed_at.map(|value| value.0).unwrap_or_default(),
            });
    }
    let mut expected = HashMap::<Entity, Entity>::new();
    for group in groups.into_values() {
        let Some(canonical) = group
            .iter()
            .max_by_key(|candidate| {
                (
                    !candidate.archived,
                    candidate.active,
                    candidate.targeted,
                    candidate.activated_at,
                    candidate.stage_changed_at,
                    candidate.entity.index().index(),
                )
            })
            .map(|candidate| candidate.entity)
        else {
            continue;
        };
        for candidate in group {
            if candidate.entity == canonical {
                continue;
            }
            expected.insert(candidate.entity, canonical);
            if candidate.duplicate != Some(canonical) {
                commands
                    .entity(candidate.entity)
                    .insert(SessionDuplicate(canonical));
            }
        }
    }
    for (entity, _) in &duplicates {
        if !expected.contains_key(&entity) {
            commands.entity(entity).remove::<SessionDuplicate>();
        }
    }
}
