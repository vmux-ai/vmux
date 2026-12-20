#[cfg(host)]
use std::collections::{HashMap, HashSet};

#[cfg(host)]
use bevy_app::{App, Plugin, PostUpdate, Update};
#[cfg(host)]
use bevy_ecs::prelude::*;
#[cfg(host)]
use vmux_api::session::SessionId;
#[cfg(host)]
use vmux_ecs::store::StoreAppExt;
#[cfg(host)]
use vmux_ecs::{
    ActivateRequest, ArchivedAt, EntityTarget, ExternalIdentityIndexPlugin,
    ExternalIdentityIndexSet, LastActivatedAt,
};

#[cfg(host)]
use canonicalize::{CanonicalizationChanges, ProviderSessionCandidate};
#[cfg(all(host, feature = "app"))]
pub(crate) use client::MetadataClientPlugin;
#[cfg(host)]
pub(crate) use metadata::MetadataPlugin;
#[cfg(host)]
pub(crate) use retention::ArchiveWrites;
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
    SessionMcpScopeMut, SessionMcpScopeOps, SetupPending, SourceUpdatedAt, Stage,
    StageChangeRequest, StageChangedAt, StageDefinition, StageId,
};

#[cfg(host)]
use crate::{AgentConversationTitle, TitlePending};

#[cfg(host)]
mod canonicalize;
#[cfg(all(host, feature = "app"))]
mod client;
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
        if !app.is_plugin_added::<crate::mutation::MutationPlugin>() {
            app.add_plugins(crate::mutation::MutationPlugin);
        }
        app.add_plugins((
            ExternalIdentityIndexPlugin::<ProviderKind, ProviderSessionId, ProviderArchive>::default(
            ),
            ExternalIdentityIndexPlugin::<
                ProviderKind,
                ProviderSessionId,
                ProviderSessionTombstone,
            >::default(),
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
        .register_stored::<Session>()
        .register_stored::<SetupPending>()
        .register_stored::<SessionId>()
        .register_stored::<AgentId>()
        .register_stored::<ProviderStage>()
        .register_stored::<ProviderArchive>()
        .register_stored::<ProviderSessionTombstone>()
        .register_stored::<SourceUpdatedAt>()
        .register_stored::<ProviderKind>()
        .register_stored::<ProviderSessionId>()
        .register_stored::<AgentConversationTitle>()
        .register_stored::<TitlePending>()
        .register_stored::<InitialPromptSubmitted>()
        .register_stored::<SessionMcpScope>()
        .register_stored::<LiveViewPolicy>()
        .register_stored::<LocalTask>()
        .add_message::<CreateRequest>()
        .add_observer(activate)
        .add_systems(Update, create.in_set(CreateSet))
        .add_systems(
            PostUpdate,
            (
                canonicalize_provider_sessions,
                bevy_ecs::schedule::ApplyDeferred,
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
    mut requests: MessageReader<CreateRequest>,
    configuration: Res<Configuration>,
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
        let mut mutation = crate::mutation::Request::local(
            request.id.clone(),
            crate::mutation::Mutation::create(crate::mutation::Creation {
                name: request.name.clone(),
                description: request.description.clone(),
                cwd: request.cwd.clone(),
                agent: request.agent.clone(),
                stage: configuration.default_stage.clone(),
                created_at: request.created_at.unwrap_or(now),
                activated_at: request.activated_at.unwrap_or(now),
                local: request.local,
            }),
        );
        if let Some((operation, uuid)) = lease {
            mutation = mutation.leased(operation, uuid);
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
            *activated_at = LastActivatedAt::now();
            return;
        }
        if let Ok(target) = targets.get(current)
            && let Ok(mut activated_at) =
                sessions.get_mut(vmux_ecs::EntityTargetOps(*target).entity())
        {
            *activated_at = LastActivatedAt::now();
            return;
        }
        let Ok(parent) = parents.get(current) else {
            return;
        };
        current = parent.parent();
    }
}

#[cfg(host)]
fn canonicalize_provider_sessions(
    mut changes: CanonicalizationChanges,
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
    if !changes.any() {
        return;
    }
    let targeted = targets
        .iter()
        .map(|target| vmux_ecs::EntityTargetOps(*target).entity())
        .collect::<HashSet<_>>();
    let mut groups = HashMap::<ProviderSessionKey, Vec<ProviderSessionCandidate>>::new();
    for (entity, kind, id, activated_at, stage_changed_at, archived, runtime, duplicate) in
        &sessions
    {
        if kind.0.is_empty() || id.0.is_empty() {
            continue;
        }
        groups
            .entry(ProviderSessionKey::from_components(kind, id))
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
            .max_by_key(|candidate| candidate.priority())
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
