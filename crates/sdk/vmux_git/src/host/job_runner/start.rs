use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, Operation, OperationRetained};
use vmux_job::{BlockingRuntime, BlockingTask, Lane, SpawnError};

use crate::event::GitOperationError;

use super::super::job::{GitReadJob, RepositoryJob};
use super::super::read::RepositoryReadRequest;
use super::super::repository::GitRepository;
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
pub(super) struct BranchFilesTask(pub(super) BlockingTask<BranchFilesOutput>);

#[derive(Component)]
pub(super) struct DiffTask(pub(super) BlockingTask<DiffOutput>);

#[derive(Component)]
pub(super) struct OperationTask(pub(super) BlockingTask<OperationOutput>);

#[derive(SystemParam)]
pub(super) struct PendingGitJobs<'w, 's, J: Component> {
    queues: Query<'w, 's, (Entity, &'static GitJobs)>,
    pending: Query<'w, 's, &'static J, Without<FailureOutput>>,
    owners: Query<'w, 's, &'static GitJob>,
    repositories: Query<'w, 's, &'static GitRepository>,
    operations: Query<'w, 's, (), With<Operation>>,
    running: Query<'w, 's, (), With<GitJobRunning>>,
    reads: Query<'w, 's, (), With<GitReadJob>>,
    presented: Query<'w, 's, (), With<vmux_ecs::PagePresented>>,
    transitioning: Query<'w, 's, (), With<vmux_ecs::PageTransition>>,
    keyboard_owners: Query<'w, 's, (), With<vmux_ecs::KeyboardOwner>>,
}

impl<J: Component + Clone> PendingGitJobs<'_, '_, J> {
    pub(super) fn owner(&self, entity: Entity) -> Option<Entity> {
        self.owners.get(entity).ok().map(|job| job.webview)
    }

    pub(super) fn has_operation(&self, entity: Entity) -> bool {
        self.operations.contains(entity)
    }

    fn owner_accepts_reads(&self, owner: Entity) -> bool {
        self.presented.contains(owner)
            || self.transitioning.contains(owner)
            || self.keyboard_owners.contains(owner)
    }

    fn candidate(&self, owner: Entity, queue: &GitJobs) -> Option<Entity> {
        if queue.iter().any(|entity| self.running.contains(entity)) {
            return None;
        }
        for entity in queue.iter() {
            if self.reads.contains(entity) && !self.owner_accepts_reads(owner) {
                continue;
            }
            return Some(entity);
        }
        None
    }

    pub(super) fn ready(&self) -> Vec<(Entity, J)> {
        let mut ready = Vec::new();
        for (owner, queue) in &self.queues {
            if ready.len() >= 8 {
                break;
            }
            let Some(entity) = self.candidate(owner, queue) else {
                continue;
            };
            let Ok(job) = self.pending.get(entity) else {
                continue;
            };
            ready.push((entity, job.clone()));
        }
        ready
    }

    pub(super) fn ready_with_repository(&self) -> Vec<(Entity, J, GitRepository)> {
        let mut ready = Vec::new();
        for (owner, queue) in &self.queues {
            if ready.len() >= 8 {
                break;
            }
            let Some(entity) = self.candidate(owner, queue) else {
                continue;
            };
            let Ok(job) = self.pending.get(entity) else {
                continue;
            };
            let Ok(repository) = self.repositories.get(entity) else {
                continue;
            };
            ready.push((entity, job.clone(), repository.clone()));
        }
        ready
    }
}

#[derive(SystemParam)]
pub(super) struct GitTaskSpawner<'w, 's> {
    runtime: Res<'w, BlockingRuntime>,
    wake: Option<Res<'w, JobWake>>,
    commands: Commands<'w, 's>,
}

impl GitTaskSpawner<'_, '_> {
    pub(super) fn spawn<T, C>(
        &mut self,
        entity: Entity,
        lane: Lane,
        wrap: fn(BlockingTask<T>) -> C,
        run: impl FnOnce() -> T + Send + 'static,
    ) where
        T: Send + 'static,
        C: Component,
    {
        let wake = self.wake.as_deref().map(|wake| wake.0.clone());
        match self.runtime.try_spawn(lane, wake, run) {
            Ok(task) => {
                self.commands
                    .entity(entity)
                    .insert((GitJobRunning, wrap(task)));
            }
            Err(SpawnError::Full) => {}
            Err(error) => {
                self.commands
                    .entity(entity)
                    .insert(FailureOutput(GitOperationError {
                        message: error.to_string(),
                    }));
            }
        }
    }
}

fn repository_jobs(jobs: PendingGitJobs<RepositoryJob>, mut commands: Commands) {
    for (entity, _) in jobs.ready() {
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
            task.0.cancel();
            commands.entity(entity).try_despawn();
            continue;
        }
        if !task.0.is_finished() {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, BranchFilesTask)>();
        match task.0.poll() {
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
            task.0.cancel();
            commands.entity(entity).try_despawn();
            continue;
        }
        if !task.0.is_finished() {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, DiffTask)>();
        match task.0.poll() {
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

type OperationTasks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut OperationTask,
        Has<GitJobRetired>,
        Has<GitJob>,
        Has<GitMutation>,
    ),
>;

fn poll_operations(mut tasks: OperationTasks, mut commands: Commands) {
    for (entity, mut task, retired, attached, mutation) in &mut tasks {
        if retired || !attached {
            task.0.cancel();
            if mutation {
                commands.entity(entity).remove::<(
                    GitJobRunning,
                    GitJobRetired,
                    GitRepository,
                    OperationRetained,
                    OperationTask,
                )>();
            } else {
                commands.entity(entity).try_despawn();
            }
            continue;
        }
        if !task.0.is_finished() {
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, OperationTask)>();
        match task.0.poll() {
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
