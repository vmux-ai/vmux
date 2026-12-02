use std::path::Path;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_path::PathIdentity;

use crate::event::GitOperationError;

use super::super::job::{GitReadJob, RepositoryJob};
use super::super::read::RepositoryRequestIdentity;
use super::super::repository::GitRepository;
use super::super::state::{GitRepositoryLoadRevision, GitState};
use super::super::status::FileGit;
use super::catalog::{CatalogOutput, CatalogSnapshotOutput};
use super::{
    BranchFilesOutput, DiffOutput, FailureOutput, GitJob, GitJobRetired, GitJobRunning, GitJobTask,
    JobPhaseSet, OperationOutput, RepositoryOutput, RetirementSet,
};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(accept)
            .add_observer(running)
            .add_observer(cancel)
            .add_systems(PostUpdate, finish_retired)
            .add_systems(Update, cancel_orphaned.in_set(RetirementSet))
            .add_systems(
                Update,
                (
                    poll_jobs::<RepositoryOutput>,
                    poll_jobs::<CatalogOutput>,
                    poll_jobs::<CatalogSnapshotOutput>,
                    poll_jobs::<BranchFilesOutput>,
                    poll_jobs::<DiffOutput>,
                    poll_jobs::<OperationOutput>,
                )
                    .in_set(JobPhaseSet::Poll),
            );
    }
}

type AcceptedJobs<'w, 's> = Query<
    'w,
    's,
    (
        &'static GitJob,
        Has<GitReadJob>,
        Option<&'static RepositoryJob>,
        Has<RepositoryRequestIdentity>,
    ),
>;

fn accept(trigger: On<Add, GitJob>, jobs: AcceptedJobs, mut commands: Commands) {
    let entity = trigger.event_target();
    let Ok((job, read, repository, identified)) = jobs.get(entity) else {
        return;
    };
    if read {
        if !identified && let Some(repository) = repository {
            commands
                .entity(entity)
                .insert(RepositoryRequestIdentity::capture(&repository.path));
        }
        return;
    }
    commands.entity(entity).insert((
        Operation::bundle("git.change").unwrap(),
        OperationTarget::new(job.webview),
    ));
}

fn running(
    trigger: On<Add, GitJobRunning>,
    operations: Query<(), With<Operation>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if operations.contains(entity) {
        commands
            .entity(entity)
            .insert((OperationState::Running, OperationRetained));
    }
}

fn cancel(
    trigger: On<Remove, GitJob>,
    jobs: Query<(Option<&OperationState>, Has<GitJobRunning>)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((state, running)) = jobs.get(entity) else {
        return;
    };
    if state
        .is_some_and(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    let mut entity = commands.entity(entity);
    if running {
        entity.try_insert(GitJobRetired);
    }
    if state.is_some() {
        entity.try_insert(OperationState::Canceled);
    }
}

type PollingJobs<'w, 's, T> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut GitJobTask<T>,
        Has<GitJobRetired>,
        Has<Operation>,
    ),
>;

fn poll_jobs<T: Component>(mut jobs: PollingJobs<T>, mut commands: Commands) {
    for (entity, mut task, retired, operation) in &mut jobs {
        if retired {
            task.task.cancel();
        }
        if !task.task.is_finished() {
            continue;
        }
        if retired {
            if operation {
                commands.entity(entity).remove::<(
                    GitJobRunning,
                    GitJobTask<T>,
                    GitJobRetired,
                    GitRepository,
                    OperationRetained,
                )>();
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        }
        let output = task.task.poll();
        let mut entity = commands.entity(entity);
        entity.remove::<(GitJobRunning, GitJobTask<T>, OperationRetained)>();
        match output {
            Some(Ok(output)) => {
                entity.insert(output);
            }
            _ => {
                entity.insert(FailureOutput(GitOperationError {
                    message: "Git job worker panicked".to_string(),
                }));
            }
        }
    }
}

type DrainedJobs<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<GitJobRetired>,
        Without<GitJobRunning>,
        Without<Operation>,
    ),
>;

fn finish_retired(jobs: DrainedJobs, mut commands: Commands) {
    for entity in &jobs {
        commands.entity(entity).despawn();
    }
}

fn cancel_orphaned(
    jobs: Query<(Entity, &GitJob, Option<&RepositoryJob>, Has<GitJobRunning>)>,
    owners: Query<(Option<&GitState>, Option<&FileGit>)>,
    load_revisions: Query<&GitRepositoryLoadRevision>,
    operations: Query<(), With<Operation>>,
    mut commands: Commands,
) {
    for (entity, job, repository, running) in &jobs {
        let Ok((state, file)) = owners.get(job.webview) else {
            if running || operations.contains(entity) {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        };
        if state.is_none() && file.is_none() {
            if running || operations.contains(entity) {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        }
        let Some((state, repository)) = state.zip(repository) else {
            continue;
        };
        if !load_revisions
            .get(job.webview)
            .is_ok_and(|revision| revision.matches(repository.revision))
            || PathIdentity::lexical(Path::new(&state.snapshot.workspace))
                != PathIdentity::lexical(&repository.path)
        {
            if running {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
        }
    }
}
