use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_ecs::profile::{ActiveProfile, ActiveProfileQuery};
use vmux_ecs::store::{
    AutoSave, Phase, State, StorePath, WorkspaceCommitCompleted, WorkspaceCommitRequest,
    WorkspaceRestore, WorkspaceStore,
};
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationCompleted, OperationRetained, OperationState, Uuid,
};

use super::commit_validation::{CommitAdmission, CommitSchema};
use super::persistence::{AutoSnapshot, WriteCompleted};
use super::schema::SnapshotFilter;
use super::snapshot::{PendingWrite, SnapshotWriter, SpaceSaveEntities, SubmitSnapshot};
use super::{DrainOrphansSet, DrainWritesSet};

pub(super) struct WorkspaceCommitPlugin;

impl Plugin for WorkspaceCommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WorkspaceCommitRequest>()
            .add_message::<WorkspaceCommitCompleted>()
            .add_systems(
                Update,
                (admit, ApplyDeferred, retire, ApplyDeferred, dispatch).chain(),
            )
            .add_systems(Update, settle.after(DrainWritesSet).after(DrainOrphansSet))
            .add_observer(capture)
            .add_observer(receive_written);
    }
}

#[derive(Component)]
pub(super) struct Commit {
    request: WorkspaceCommitRequest,
    store: Entity,
    revision: u64,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CommitFlight {
    revision: u64,
    capture: Uuid,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CommitRetired(String);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CommitOutcome(Result<(), String>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CommitFinished;

#[derive(Event)]
pub(super) struct SnapshotCaptured {
    pub(super) capture: Uuid,
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) revision: u64,
    pub(super) commit: bool,
    pub(super) writer: Option<SnapshotWriter>,
}

fn admit(
    mut requests: MessageReader<WorkspaceCommitRequest>,
    existing: Query<&Commit>,
    mut admission: CommitAdmission,
    requesters: Query<Option<&OperationState>>,
    schema: CommitSchema,
    mut replies: MessageWriter<WorkspaceCommitCompleted>,
    mut commands: Commands,
) {
    let mut seen = Vec::<WorkspaceCommitRequest>::new();
    for request in requests.read() {
        let previous = existing
            .iter()
            .find(|commit| commit.request.request_id == request.request_id)
            .map(|commit| &commit.request)
            .or_else(|| {
                seen.iter()
                    .find(|previous| previous.request_id == request.request_id)
            });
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
        let store = match admission.source(request) {
            Ok(store) => store,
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
                continue;
            }
        };
        let mut stores = admission.state.p1();
        let (_, _, _, mut state, filter, _) = stores.get_mut(store).unwrap();
        let result = match requesters.get(request.requester) {
            Err(_) => Err("Workspace commit requester is absent".to_string()),
            Ok(Some(OperationState::Canceled | OperationState::Failed)) => {
                Err("Workspace commit requester is canceled".to_string())
            }
            Ok(_) => schema
                .required(request.required, &filter.components)
                .map(|_| ()),
        };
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
            continue;
        }
        let revision = state
            .loaded
            .unwrap_or_default()
            .max(state.dirty.unwrap_or_default())
            .max(state.saving.unwrap_or_default());
        state.dirty = Some(revision.saturating_add(1));
        let revision = state.dirty.unwrap();
        commands.spawn((
            Name::new("Accepted workspace commit"),
            OperationBundle::try_new("workspace.commit")
                .unwrap()
                .running(),
            OperationRetained,
            Commit {
                request: request.clone(),
                store,
                revision,
            },
        ));
    }
}

fn retire(
    commits: Query<
        (Entity, &Commit, Has<CommitFlight>),
        (
            Without<CommitFinished>,
            Without<CommitOutcome>,
            Without<CommitRetired>,
        ),
    >,
    sources: Query<
        (
            &StorePath,
            &EntityTarget<ActiveProfile>,
            &State,
            &WorkspaceRestore,
        ),
        With<AutoSave<WorkspaceStore>>,
    >,
    requesters: Query<Option<&OperationState>>,
    profiles: Query<ActiveProfileQuery>,
    mut commands: Commands,
) {
    let active_profile = profiles.single().ok();
    for (entity, commit, flight) in &commits {
        let current = sources
            .get(commit.store)
            .is_ok_and(|(path, source, state, restore)| {
                path.0 == commit.request.path
                    && vmux_ecs::EntityTargetOps(*source).entity() == commit.request.profile
                    && state.phase == Phase::Ready
                    && restore.complete
            })
            && active_profile.as_ref().is_some_and(|profile| {
                profile.entity == commit.request.profile
                    && profile.directories.0.store().join("store.ron") == commit.request.path
            });
        let requester = requesters.get(commit.request.requester).is_ok_and(|state| {
            !matches!(
                state,
                Some(OperationState::Canceled | OperationState::Failed)
            )
        });
        if current && requester {
            continue;
        }
        let error = "Workspace commit source or requester retired".to_string();
        if flight {
            commands.entity(entity).insert(CommitRetired(error));
        } else {
            commands.entity(entity).insert(CommitOutcome(Err(error)));
        }
    }
}

fn dispatch(
    commits: Query<
        &Commit,
        (
            Without<CommitFlight>,
            Without<CommitOutcome>,
            Without<CommitFinished>,
        ),
    >,
    sources: Query<
        (Entity, &State, &StorePath, &SnapshotFilter),
        (With<AutoSave<WorkspaceStore>>, Without<PendingWrite>),
    >,
    saved: SpaceSaveEntities,
    mut commands: Commands,
) {
    for (entity, state, path, filter) in &sources {
        if state.phase != Phase::Ready || state.error.is_some() {
            continue;
        }
        if !commits.iter().any(|commit| commit.store == entity) {
            continue;
        }
        let save =
            SnapshotWriter::snapshot(path.0.clone(), saved.excluded(), filter.components.clone());
        commands.trigger(AutoSnapshot {
            target: EntityTarget::new(entity),
            path: path.0.clone(),
            save: Some(save),
            commit: true,
        });
    }
}

fn capture(
    mut captured: On<SnapshotCaptured>,
    mut commits: Query<
        (Entity, &mut Commit),
        (
            Without<CommitFlight>,
            Without<CommitOutcome>,
            Without<CommitFinished>,
        ),
    >,
    schema: CommitSchema,
    profiles: Query<ActiveProfileQuery>,
    requesters: Query<Option<&OperationState>>,
    mut stores: Query<&mut State, With<AutoSave<WorkspaceStore>>>,
    restores: Query<&WorkspaceRestore, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let Some(writer) = captured.writer.take() else {
        return;
    };
    let active_profile = profiles.single().ok();
    let ready = stores
        .get_mut(vmux_ecs::EntityTargetOps(captured.target).entity())
        .is_ok_and(|state| state.phase == Phase::Ready && state.saving == Some(captured.revision))
        && restores
            .get(vmux_ecs::EntityTargetOps(captured.target).entity())
            .is_ok_and(|restore| restore.complete);
    let mut included = false;
    for (entity, mut commit) in &mut commits {
        if commit.store != vmux_ecs::EntityTargetOps(captured.target).entity()
            || commit.request.path != writer.path
            || commit.revision > captured.revision
        {
            continue;
        }
        let requester = requesters.get(commit.request.requester).is_ok_and(|state| {
            !matches!(
                state,
                Some(OperationState::Canceled | OperationState::Failed)
            )
        });
        let source = active_profile.as_ref().is_some_and(|profile| {
            profile.entity == commit.request.profile
                && profile.directories.0.store().join("store.ron") == writer.path
        });
        if !ready || !requester || !source || !schema.captured(commit.request.required, &writer) {
            commands.entity(entity).insert(CommitOutcome(Err(
                "Required workspace data was not captured".into(),
            )));
            continue;
        }
        commit.revision = captured.revision;
        commands.entity(entity).insert(CommitFlight {
            revision: captured.revision,
            capture: captured.capture.clone(),
        });
        included = true;
    }
    if captured.commit && !included {
        if let Ok(mut state) = stores.get_mut(vmux_ecs::EntityTargetOps(captured.target).entity())
            && state.saving == Some(captured.revision)
        {
            state.saving = None;
            state.dirty = Some(state.dirty.unwrap_or_default().max(captured.revision));
            state.error = Some("Workspace commit has no current included requirement".into());
        }
        return;
    }
    commands.queue(SubmitSnapshot {
        capture: captured.capture.clone(),
        target: captured.target,
        revision: captured.revision,
        writer,
    });
}

fn receive_written(
    written: On<WriteCompleted>,
    commits: Query<(Entity, &Commit, &CommitFlight, Option<&CommitRetired>)>,
    mut commands: Commands,
) {
    for (entity, commit, flight, retired) in &commits {
        if commit.store != vmux_ecs::EntityTargetOps(written.target).entity()
            || commit.request.path != written.path
            || flight.revision != written.revision
            || flight.capture != written.capture
        {
            continue;
        }
        commands.entity(entity).remove::<CommitFlight>();
        if let Some(retired) = retired {
            commands
                .entity(entity)
                .insert(CommitOutcome(Err(retired.0.clone())));
        } else if written.result.is_ok() {
            commands.entity(entity).insert(CommitOutcome(Ok(())));
        }
    }
}

fn settle(
    commits: Query<
        (Entity, &Commit, &CommitOutcome),
        (Without<CommitFlight>, Without<CommitFinished>),
    >,
    profiles: Query<ActiveProfileQuery>,
    requesters: Query<Option<&OperationState>>,
    sources: Query<
        (
            &StorePath,
            &EntityTarget<ActiveProfile>,
            &State,
            &WorkspaceRestore,
        ),
        With<AutoSave<WorkspaceStore>>,
    >,
    mut replies: MessageWriter<WorkspaceCommitCompleted>,
    mut commands: Commands,
) {
    let active_profile = profiles.single().ok();
    for (entity, commit, outcome) in &commits {
        let mut result = outcome.0.clone();
        let requester = requesters.get(commit.request.requester).is_ok_and(|state| {
            !matches!(
                state,
                Some(OperationState::Canceled | OperationState::Failed)
            )
        });
        let source = sources
            .get(commit.store)
            .is_ok_and(|(path, profile, state, restore)| {
                path.0 == commit.request.path
                    && vmux_ecs::EntityTargetOps(*profile).entity() == commit.request.profile
                    && state.phase == Phase::Ready
                    && restore.complete
            });
        let profile_matches = active_profile.as_ref().is_some_and(|profile| {
            profile.entity == commit.request.profile
                && profile.directories.0.store().join("store.ron") == commit.request.path
        });
        if !profile_matches || !requester || !source {
            result = Err("Workspace commit delivery owner retired".into());
        }
        replies.write(WorkspaceCommitCompleted {
            request_id: commit.request.request_id.clone(),
            requester: commit.request.requester,
            profile: commit.request.profile,
            store: commit.store,
            path: commit.request.path.clone(),
            revision: commit.revision,
            result: result.clone(),
        });
        commands.trigger(OperationCompleted { entity, result });
        commands
            .entity(entity)
            .remove::<OperationRetained>()
            .insert(CommitFinished);
    }
}
