use bevy_app::{App, AppExit, Last, Plugin as BevyPlugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use std::time::{Duration, Instant};
use vmux_ecs::{
    Active, BaseRevision, EntityTarget, Operation, OperationBundle, OperationError, OperationState,
    Revision, SessionSet,
};
use vmux_job::{BlockingTaskFailed, JobSet};

use super::codec::Content;
use super::file::{FileJob, PendingPreferenceIo, PreferenceIoOutcome, PreferenceIoPlugin};
use super::{AgentPreferences, Drain, File, FilePath, Kind, Loaded, Queued, Ready, Root};

pub(super) struct SyncPlugin;

impl BevyPlugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PreferenceIoPlugin)
            .configure_sets(Update, SubmitSet.before(JobSet::Submit))
            .add_systems(
                Update,
                (rearm, cancel_reparented, read).chain().in_set(SubmitSet),
            )
            .add_systems(
                Update,
                finish
                    .after(JobSet::Apply)
                    .before(SessionSet::ModelSelection),
            )
            .add_systems(PostUpdate, (settle, write, retire).chain())
            .add_message::<AppExit>()
            .add_observer(finalize)
            .add_observer(read_exit)
            .add_observer(write_exit)
            .add_systems(Last, flush_exit);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SubmitSet;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Unavailable;

#[derive(Component, Clone, Copy)]
struct ExpectedRoot(Entity);

fn cancel_reparented(
    mut operations: Query<(Option<&ChildOf>, &ExpectedRoot, &mut OperationState), With<Operation>>,
) {
    for (parent, expected, mut state) in &mut operations {
        if matches!(*state, OperationState::Pending | OperationState::Running)
            && parent.map(ChildOf::parent) != Some(expected.0)
        {
            *state = OperationState::Canceled;
        }
    }
}

#[derive(EntityEvent)]
struct Finalize {
    #[event_target]
    file: Entity,
    deadline: Instant,
}

#[derive(EntityEvent)]
struct ReadBeforeExit {
    #[event_target]
    file: Entity,
    deadline: Instant,
}

#[derive(EntityEvent)]
struct WriteBeforeExit {
    #[event_target]
    file: Entity,
    deadline: Instant,
}

fn rearm(
    roots: Query<Ref<Active>, With<Root>>,
    mut files: Query<(
        Entity,
        &ChildOf,
        &mut File,
        &Revision,
        &BaseRevision,
        Has<Unavailable>,
    )>,
    mut commands: Commands,
) {
    for (entity, parent, mut file, revision, saved, unavailable) in &mut files {
        if roots
            .get(parent.parent())
            .is_ok_and(|active| active.is_added())
            && !file.retry_allowed
        {
            file.retry_allowed = true;
            if unavailable && revision.0 == saved.0 {
                commands.entity(entity).try_remove::<(Ready, Unavailable)>();
            }
        }
    }
}

fn read(
    roots: Query<(), (With<Root>, With<Active>)>,
    mut files: Query<(Entity, &ChildOf, &Kind, &FilePath, &Revision, &mut File), Without<Ready>>,
    mut commands: Commands,
) {
    for (entity, parent, kind, path, revision, mut file) in &mut files {
        if file.pending.is_some() || !file.retry_allowed || !roots.contains(parent.parent()) {
            continue;
        }
        let operation = commands
            .spawn((
                OperationBundle::try_new("agent-preferences.read").unwrap(),
                PendingPreferenceIo {
                    job: FileJob::read(path, *kind),
                },
                ExpectedRoot(parent.parent()),
                EntityTarget::<File>::new(entity),
                BaseRevision(revision.0),
                *kind,
                ChildOf(parent.parent()),
            ))
            .id();
        file.pending = Some(operation);
    }
}

fn write(
    preferences: AgentPreferences,
    mut files: Query<
        (
            Entity,
            &ChildOf,
            &Kind,
            &FilePath,
            &Revision,
            &BaseRevision,
            &mut File,
        ),
        With<Ready>,
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut queued = false;
    for (entity, parent, kind, path, revision, saved, mut file) in &mut files {
        if file.pending.is_some() || !file.retry_allowed || revision.0 == saved.0 {
            continue;
        }
        let update = match super::codec::SectionUpdate::capture(&preferences, entity, *kind) {
            Ok(update) => update,
            Err(error) => {
                file.retry_allowed = false;
                tracing::warn!("preference snapshot encoding failed: {error}");
                continue;
            }
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("agent-preferences.write").unwrap(),
                PendingPreferenceIo {
                    job: FileJob::write(path, *kind, update),
                },
                ExpectedRoot(parent.parent()),
                EntityTarget::<File>::new(entity),
                BaseRevision(revision.0),
                *kind,
                ChildOf(parent.parent()),
            ))
            .id();
        file.pending = Some(operation);
        queued = true;
    }
    if queued && let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn finish(
    mut jobs: Query<
        (
            Entity,
            &EntityTarget<File>,
            &BaseRevision,
            &Kind,
            &ChildOf,
            &ExpectedRoot,
            Option<&mut PreferenceIoOutcome>,
            Option<&BlockingTaskFailed<PreferenceIoOutcome>>,
            &mut OperationState,
        ),
        (
            Without<File>,
            Or<(
                With<PreferenceIoOutcome>,
                With<BlockingTaskFailed<PreferenceIoOutcome>>,
            )>,
        ),
    >,
    mut files: Query<(
        &ChildOf,
        &Kind,
        &mut File,
        &Revision,
        &mut BaseRevision,
        Has<Ready>,
    )>,
    roots: Query<(), (With<Root>, With<Active>)>,
    mut commands: Commands,
) {
    for (operation, target, captured, kind, owner, expected_root, outcome, failed, mut state) in
        &mut jobs
    {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let Ok((parent, current_kind, mut file, revision, mut saved, ready)) =
            files.get_mut(vmux_ecs::EntityTargetOps(*target).entity())
        else {
            *state = OperationState::Canceled;
            continue;
        };
        if owner.parent() != expected_root.0
            || owner.parent() != parent.parent()
            || *kind != *current_kind
            || file.pending != Some(operation)
        {
            *state = OperationState::Canceled;
            continue;
        }
        file.pending = None;
        commands
            .entity(operation)
            .remove::<(PreferenceIoOutcome, BlockingTaskFailed<PreferenceIoOutcome>)>();
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("preference result consumed".to_string())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match value {
            Ok(Content::Written) => {
                saved.0 = captured.0;
                *state = OperationState::Succeeded;
                commands
                    .entity(vmux_ecs::EntityTargetOps(*target).entity())
                    .try_remove::<Unavailable>();
            }
            Ok(content) => {
                *state = OperationState::Succeeded;
                if roots.contains(parent.parent()) && revision.0 == captured.0 {
                    commands.trigger(Loaded {
                        file: vmux_ecs::EntityTargetOps(*target).entity(),
                        content,
                    });
                    commands
                        .entity(vmux_ecs::EntityTargetOps(*target).entity())
                        .try_remove::<(Unavailable, OperationError)>();
                }
            }
            Err(error) => {
                file.retry_allowed = false;
                *state = OperationState::Failed;
                if let Ok(failure) = OperationError::new(error.clone()) {
                    commands.entity(operation).insert(failure);
                }
                if !ready {
                    commands
                        .entity(vmux_ecs::EntityTargetOps(*target).entity())
                        .insert(Unavailable);
                    if let Ok(failure) = OperationError::new(error.clone()) {
                        commands
                            .entity(vmux_ecs::EntityTargetOps(*target).entity())
                            .insert(failure);
                    }
                }
                tracing::warn!("preference file IO failed: {error}");
            }
        }
    }
}

fn settle(
    mut files: Query<(Entity, &mut File, Has<Ready>)>,
    operations: Query<&OperationState, With<Operation>>,
    mut commands: Commands,
) {
    for (entity, mut file, ready) in &mut files {
        let Some(operation) = file.pending else {
            continue;
        };
        if operations
            .get(operation)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        file.pending = None;
        file.retry_allowed = false;
        if !ready {
            commands.entity(entity).insert(Unavailable);
            commands
                .entity(entity)
                .insert(OperationError::new("preference initial read was canceled").unwrap());
        }
    }
}

fn flush_exit(
    mut exits: MessageReader<AppExit>,
    files: Query<
        (
            Entity,
            Option<&ChildOf>,
            Option<&Revision>,
            Option<&BaseRevision>,
            Has<Ready>,
        ),
        With<File>,
    >,
    active: Query<(), With<Active>>,
    mut commands: Commands,
) {
    if exits.read().next().is_none() {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut ordered = Vec::new();
    for (file, parent, revision, saved, ready) in &files {
        let active = parent.is_some_and(|parent| active.contains(parent.parent()));
        let dirty = revision.map(|revision| revision.0) != saved.map(|saved| saved.0);
        ordered.push((!active, !dirty, !ready, file));
    }
    ordered.sort_unstable();
    for (_, _, _, file) in ordered {
        commands.trigger(Finalize { file, deadline });
    }
}

fn finalize(
    request: On<Finalize>,
    mut files: Query<&mut File, (With<Kind>, With<FilePath>)>,
    mut commands: Commands,
) {
    if Instant::now() >= request.deadline {
        tracing::warn!("preference exit finalization exceeded its lock budget");
        return;
    }
    let Ok(mut file) = files.get_mut(request.file) else {
        return;
    };
    if let Some(operation) = file.pending.take() {
        commands.entity(operation).try_despawn();
    }
    commands.trigger(ReadBeforeExit {
        file: request.file,
        deadline: request.deadline,
    });
}

fn read_exit(
    request: On<ReadBeforeExit>,
    mut files: Query<(
        &mut File,
        &Kind,
        &FilePath,
        Option<&Revision>,
        Option<&BaseRevision>,
        Has<Ready>,
    )>,
    queued: Query<&ChildOf, With<Queued>>,
    mut commands: Commands,
) {
    let Ok((mut file, kind, path, revision, saved, ready)) = files.get_mut(request.file) else {
        return;
    };
    let queued = queued.iter().any(|parent| parent.parent() == request.file);
    let dirty = revision.map(|revision| revision.0) != saved.map(|saved| saved.0);
    if !queued && !dirty {
        return;
    }
    if !ready {
        match FileJob::read(path, *kind).execute_until(request.deadline) {
            Ok(content) => {
                commands.trigger(Loaded {
                    file: request.file,
                    content,
                });
                commands
                    .entity(request.file)
                    .remove::<(Unavailable, OperationError)>();
            }
            Err(error) => {
                file.retry_allowed = false;
                commands.entity(request.file).insert(Unavailable);
                tracing::warn!("preference exit read failed: {error}");
                return;
            }
        }
    }
    commands.trigger(Drain { file: request.file });
    commands.trigger(WriteBeforeExit {
        file: request.file,
        deadline: request.deadline,
    });
}

fn write_exit(
    request: On<WriteBeforeExit>,
    files: Query<(&Kind, &FilePath, &Revision, &BaseRevision), With<File>>,
    preferences: AgentPreferences,
    mut commands: Commands,
) {
    let Ok((kind, path, revision, saved)) = files.get(request.file) else {
        return;
    };
    if revision.0 == saved.0 {
        return;
    }
    let update = match super::codec::SectionUpdate::capture(&preferences, request.file, *kind) {
        Ok(update) => update,
        Err(error) => {
            tracing::warn!("preference exit encoding failed: {error}");
            return;
        }
    };
    match FileJob::write(path, *kind, update).execute_until(request.deadline) {
        Ok(Content::Written) => {
            commands
                .entity(request.file)
                .insert(BaseRevision(revision.0))
                .remove::<Unavailable>();
        }
        Ok(_) => {}
        Err(error) => tracing::warn!("preference exit flush failed: {error}"),
    }
}

fn retire(
    roots: Query<Entity, (With<Root>, Without<Active>)>,
    files: Query<(Entity, &ChildOf, &File, &Revision, &BaseRevision)>,
    queued: Query<&ChildOf, With<Queued>>,
    operations: Query<&ChildOf, With<Operation>>,
    mut commands: Commands,
) {
    for root in &roots {
        if operations.iter().any(|parent| parent.parent() == root) {
            continue;
        }
        if files.iter().any(|(entity, parent, file, revision, saved)| {
            parent.parent() == root
                && (file.pending.is_some()
                    || revision.0 != saved.0
                    || queued.iter().any(|parent| parent.parent() == entity))
        }) {
            continue;
        }
        commands.entity(root).despawn();
    }
}
