use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{JobWake, KeyboardOwner, OperationRetained, PagePresented, PageTransition};
use vmux_job::{Lane, SpawnError, WorkerRuntime, WorkerTask};

use crate::event::GitOperationError;

use super::super::job::{GitReadJob, RepositoryJob};
use super::super::read::RepositoryReadRequest;
use super::super::repository::Repository;
use super::{
    BranchFilesOutput, DiffOutput, FailureOutput, GitJob, GitJobRetired, GitJobRunning, GitJobs,
    GitMutation, JobPhaseSet, OperationOutput,
};
use operations::OperationStartPlugin;
use working_tree::WorkingTreeStartPlugin;

mod operations;
mod working_tree;

pub(super) struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((WorkingTreeStartPlugin, OperationStartPlugin))
            .add_systems(Update, repository_jobs.in_set(JobPhaseSet::Start))
            .add_systems(
                Update,
                (poll_branch_files, poll_diffs, poll_operations).in_set(JobPhaseSet::Poll),
            );
    }
}

#[derive(Component)]
pub(super) struct BranchFilesTask(pub(super) WorkerTask<BranchFilesOutput>);

#[derive(Component)]
pub(super) struct DiffTask(pub(super) WorkerTask<DiffOutput>);

#[derive(Component)]
pub(super) struct OperationTask(pub(super) WorkerTask<OperationOutput>);

#[derive(QueryData)]
pub(super) struct QueueOwnerData {
    pub(super) jobs: &'static GitJobs,
    pub(super) presented: Has<PagePresented>,
    pub(super) transitioning: Has<PageTransition>,
    pub(super) keyboard_owner: Has<KeyboardOwner>,
}

#[derive(QueryData)]
pub(super) struct PendingJobData<J: Component> {
    pub(super) job: Option<&'static J>,
    pub(super) repository: Option<&'static Repository>,
    pub(super) running: Has<GitJobRunning>,
    pub(super) read: Has<GitReadJob>,
    pub(super) failed: Has<FailureOutput>,
}

#[derive(Clone, Copy)]
pub(super) struct ReadyCandidate(pub(super) Option<Entity>);

impl<'w, 's, J: Component>
    From<(
        &QueueOwnerDataItem<'w, 's>,
        &Query<'_, '_, PendingJobData<J>, With<GitJob>>,
    )> for ReadyCandidate
{
    fn from(
        (owner, jobs): (
            &QueueOwnerDataItem<'w, 's>,
            &Query<'_, '_, PendingJobData<J>, With<GitJob>>,
        ),
    ) -> Self {
        if owner
            .jobs
            .iter()
            .any(|entity| jobs.get(entity).is_ok_and(|item| item.running))
        {
            return Self(None);
        }
        let accepts_reads = owner.presented || owner.transitioning || owner.keyboard_owner;
        for entity in owner.jobs.iter() {
            if let Ok(item) = jobs.get(entity) {
                if item.read && !accepts_reads {
                    continue;
                }
                if !item.failed && item.job.is_some() {
                    return Self(Some(entity));
                }
                return Self(None);
            }
        }
        Self(None)
    }
}

pub(super) struct SpawnGitTask<T, C, F> {
    pub(super) entity: Entity,
    pub(super) lane: Lane,
    pub(super) wrap: fn(WorkerTask<T>) -> C,
    pub(super) run: F,
}

impl<T, C, F> Command for SpawnGitTask<T, C, F>
where
    T: Send + 'static,
    C: Component,
    F: FnOnce() -> T + Send + 'static,
{
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.entity).is_err() {
            return;
        }
        let wake = world.get_resource::<JobWake>().map(|wake| wake.0.clone());
        let result = WorkerTask::try_from((
            &world.resource::<WorkerRuntime>().0,
            self.lane,
            wake,
            self.run,
        ));
        let Ok(mut entity) = world.get_entity_mut(self.entity) else {
            return;
        };
        match result {
            Ok(task) => {
                entity.insert((GitJobRunning, (self.wrap)(task)));
            }
            Err(SpawnError::Full) => {}
            Err(error) => {
                entity.insert(FailureOutput(GitOperationError {
                    message: error.to_string(),
                }));
            }
        }
    }
}

fn repository_jobs(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<RepositoryJob>, With<GitJob>>,
    mut commands: Commands,
) {
    let mut started = 0usize;
    for owner in &queues {
        if started >= 8 {
            break;
        }
        let Some(entity) = ReadyCandidate::from((&owner, &jobs)).0 else {
            continue;
        };
        started += 1;
        commands.trigger(RepositoryReadRequest { entity });
    }
}

fn poll_branch_files(
    mut tasks: Query<(
        Entity,
        &mut BranchFilesTask,
        Has<GitJobRetired>,
        Has<GitJob>,
    )>,
    mut commands: Commands,
) {
    for (entity, mut task, retired, attached) in &mut tasks {
        if retired || !attached {
            let () = (&mut task.0).into();
            commands.entity(entity).try_despawn();
            continue;
        }
        if !bool::from(&task.0) {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, BranchFilesTask)>();
        match task.0.next() {
            Some(Ok(output)) => {
                entity_commands.insert(output);
            }
            Some(Err(panic)) => {
                entity_commands.insert(FailureOutput::from(panic));
            }
            None => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: "blocking job failed".to_string(),
                }));
            }
        }
    }
}

fn poll_diffs(
    mut tasks: Query<(Entity, &mut DiffTask, Has<GitJobRetired>, Has<GitJob>)>,
    mut commands: Commands,
) {
    for (entity, mut task, retired, attached) in &mut tasks {
        if retired || !attached {
            let () = (&mut task.0).into();
            commands.entity(entity).try_despawn();
            continue;
        }
        if !bool::from(&task.0) {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, DiffTask)>();
        match task.0.next() {
            Some(Ok(output)) => {
                entity_commands.insert(output);
            }
            Some(Err(panic)) => {
                entity_commands.insert(FailureOutput::from(panic));
            }
            None => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: "blocking job failed".to_string(),
                }));
            }
        }
    }
}

fn poll_operations(
    mut tasks: Query<(
        Entity,
        &mut OperationTask,
        Has<GitJobRetired>,
        Has<GitJob>,
        Has<GitMutation>,
    )>,
    mut commands: Commands,
) {
    for (entity, mut task, retired, attached, mutation) in &mut tasks {
        if retired || !attached {
            let () = (&mut task.0).into();
            if mutation {
                commands.entity(entity).remove::<(
                    GitJobRunning,
                    GitJobRetired,
                    Repository,
                    OperationRetained,
                    OperationTask,
                )>();
            } else {
                commands.entity(entity).try_despawn();
            }
            continue;
        }
        if !bool::from(&task.0) {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, OperationTask)>();
        match task.0.next() {
            Some(Ok(output)) => {
                entity_commands.insert(output);
            }
            Some(Err(panic)) => {
                entity_commands.insert(FailureOutput::from(panic));
            }
            None => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: "blocking job failed".to_string(),
                }));
            }
        }
    }
}
