use bevy_app::prelude::*;
use bevy_ecs::component::Components;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_ecs::resource::IsResource;
use vmux_contract::store::{
    WorkspaceCommitCompleted, WorkspaceCommitRequest, WorkspaceRestore, WorkspaceStore,
    WorkspaceStored,
};
use vmux_ecs::{EntityTarget, EntityTargetOps, OperationBundle, OperationRetained, OperationState};
use vmux_profile::{ActiveProfile, ActiveProfileQuery, SessionEnvironment};
use vmux_store::{AutoSave, Phase, Save, State, StorePath};

use super::super::hydration::RestoreFailure;
use super::super::recovery::WorkspaceLoadRefused;
use super::super::schema::SnapshotFilter;
use super::{Commit, CommitCandidate, CommitPhase};

pub(super) struct CommitAdmissionPlugin;

impl Plugin for CommitAdmissionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                admit.in_set(CommitPhase::Admit),
                validate.in_set(CommitPhase::Validate),
            ),
        );
    }
}

fn admit(
    mut requests: PopulatedMessageReader<WorkspaceCommitRequest>,
    existing: Query<&Commit>,
    refused: Option<Res<WorkspaceLoadRefused>>,
    failures: Query<(&StorePath, &RestoreFailure)>,
    stores: Query<(
        Entity,
        &StorePath,
        Option<&EntityTarget<ActiveProfile>>,
        &State,
        Option<&WorkspaceRestore>,
        Has<AutoSave<WorkspaceStore>>,
    )>,
    profiles: Query<ActiveProfileQuery>,
    mut replies: MessageWriter<WorkspaceCommitCompleted>,
    mut commands: Commands,
) {
    let mut seen = Vec::<WorkspaceCommitRequest>::new();
    let current = profiles.single().ok();
    for request in requests.read() {
        let previous = existing
            .iter()
            .find(|c| c.request.request_id == request.request_id)
            .map(|c| &c.request)
            .or_else(|| seen.iter().find(|p| p.request_id == request.request_id));
        if let Some(previous) = previous {
            if previous != request {
                replies.write(WorkspaceCommitCompleted {
                    request_id: request.request_id.clone(),
                    requester: request.requester,
                    profile: request.profile,
                    store: Entity::PLACEHOLDER,
                    path: request.path.clone(),
                    revision: 0,
                    result: Err("Commit request identity was reused for different work".into()),
                });
            }
            continue;
        }
        seen.push(request.clone());
        let profile_ok = current.as_ref().is_some_and(|profile| {
            profile.entity == request.profile
                && profile.directories.0.store().join("store.ron") == request.path
        });
        let blocked = SessionEnvironment::from(()).test
            || refused.is_some()
            || stores
                .iter()
                .any(|(_, s, _, st, _, _)| s.0 == request.path && st.phase != Phase::Ready)
            || failures.iter().any(|(s, f)| {
                let fail = s.0 == request.path && f.backup.is_none();
                if fail {
                    tracing::warn!(
                        "Workspace save blocked until the failed restore can be backed up: {:?}",
                        s.0
                    );
                }
                fail
            });
        let source = if !profile_ok {
            Err("Workspace commit profile is not current".into())
        } else if blocked {
            Err("Workspace save admission refused the commit".into())
        } else {
            let mut matching = None;
            let mut error = None;
            for (entity, path, owner, state, restore, is_auto) in &stores {
                let (Some(owner), Some(restore)) = (owner, restore) else {
                    continue;
                };
                if !is_auto
                    || path.0 != request.path
                    || EntityTargetOps(*owner).entity() != request.profile
                {
                    continue;
                }
                if matching.is_some() {
                    error = Some("Workspace commit source is ambiguous".into());
                    break;
                }
                if state.phase != Phase::Ready || !restore.complete {
                    error = Some("Workspace restore is not ready".into());
                    break;
                }
                matching = Some(entity);
            }
            match error {
                Some(err) => Err(err),
                None => matching.ok_or_else(|| {
                    "Workspace commit source does not match the profile and path".into()
                }),
            }
        };
        match source {
            Ok(store) => {
                commands.spawn(CommitCandidate {
                    request: request.clone(),
                    store,
                });
            }
            Err(error) => {
                replies.write(WorkspaceCommitCompleted {
                    request_id: request.request_id.clone(),
                    requester: request.requester,
                    profile: request.profile,
                    store: Entity::PLACEHOLDER,
                    path: request.path.clone(),
                    revision: 0,
                    result: Err(error),
                });
            }
        }
    }
}

fn validate(
    candidates: Populated<(Entity, &CommitCandidate)>,
    requesters: Query<Option<&OperationState>>,
    mut stores: Query<(&mut State, &SnapshotFilter), With<AutoSave<WorkspaceStore>>>,
    entities: Query<
        EntityRef,
        (
            With<Save>,
            Without<AutoSave<WorkspaceStore>>,
            Without<Commit>,
            Without<IsResource>,
        ),
    >,
    registry: Res<AppTypeRegistry>,
    components: &Components,
    mut replies: MessageWriter<WorkspaceCommitCompleted>,
    mut commands: Commands,
) {
    let registry = registry.read();
    for (candidate_entity, candidate) in &candidates {
        let request = &candidate.request;
        let store = candidate.store;
        let requester_ok = match requesters.get(request.requester) {
            Err(_) => Err("Workspace commit requester is absent".to_string()),
            Ok(Some(OperationState::Canceled | OperationState::Failed)) => {
                Err("Workspace commit requester is canceled".to_string())
            }
            Ok(_) => Ok(()),
        };
        let Ok((mut state, filter)) = stores.get_mut(store) else {
            commands.entity(candidate_entity).despawn();
            continue;
        };
        let result = requester_ok.and_then(|()| {
            let entity = entities
                .get(request.required)
                .map_err(|_| "Required entity is absent".to_string())?;
            if !entity.contains::<Save>() {
                return Err("Required entity is not stored".into());
            }
            let mut found = false;
            for component in entity.archetype().components() {
                let Some(id) = components.get_info(*component).and_then(|i| i.type_id()) else {
                    continue;
                };
                let Some(reg) = registry.get(id) else {
                    continue;
                };
                if reg.data::<WorkspaceStored>().is_none() {
                    continue;
                }
                if !filter.components.is_allowed_by_id(id)
                    || reg.data::<ReflectComponent>().is_none()
                {
                    return Err(
                        "Required registered component is omitted by the workspace schema".into(),
                    );
                }
                found = true;
            }
            found
                .then_some(())
                .ok_or_else(|| "Required entity has no registered workspace data".into())
        });
        if let Err(error) = result {
            replies.write(WorkspaceCommitCompleted {
                request_id: request.request_id.clone(),
                requester: request.requester,
                profile: request.profile,
                store,
                path: request.path.clone(),
                revision: 0,
                result: Err(error),
            });
            commands.entity(candidate_entity).despawn();
            continue;
        }
        let revision = state
            .loaded
            .unwrap_or_default()
            .max(state.dirty.unwrap_or_default())
            .max(state.saving.unwrap_or_default())
            .saturating_add(1);
        state.dirty = Some(revision);
        commands
            .entity(candidate_entity)
            .remove::<CommitCandidate>()
            .insert((
                Name::new("Accepted workspace commit"),
                OperationBundle::named("workspace.commit").running(),
                OperationRetained,
                Commit {
                    request: request.clone(),
                    store,
                    revision,
                },
            ));
    }
}
