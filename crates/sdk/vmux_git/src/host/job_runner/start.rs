use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Operation, OperationRetained};
use vmux_job::{JobPlugin as VmuxJobPlugin, JobRequest, JobResult};

use crate::event::GitOperationError;

use super::super::job::{
    AmendJob, BranchFilesJob, CheckoutCommitJob, CherryPickJob, CommitJob, CreateBranchJob,
    DeleteBranchJob, DiffJob, DiscardJob, FastForwardJob, FetchJob, GitReadJob, HunkJob, MergeJob,
    PullJob, PushJob, RebaseJob, RepositoryJob, RevertJob, StageAllJob, StageJob, StashDropJob,
    StashPopJob, StashPushJob, UnstageJob,
};
use super::super::read::RepositoryReadRequest;
use super::super::repository::GitRepository;
use super::work::{GitExec, GitWork};
use super::{FailureOutput, GitJob, GitJobRetired, GitJobRunning, GitJobs, JobPhaseSet};

type PrimaryGitJobs = (
    GitExec<BranchFilesJob>,
    GitExec<DiffJob>,
    GitExec<StageJob>,
    GitExec<UnstageJob>,
    GitExec<DiscardJob>,
    GitExec<CommitJob>,
    GitExec<FetchJob>,
    GitExec<PullJob>,
    GitExec<PushJob>,
    GitExec<StageAllJob>,
    GitExec<HunkJob>,
);

type ExtendedGitJobs = (
    GitExec<AmendJob>,
    GitExec<CheckoutCommitJob>,
    GitExec<CherryPickJob>,
    GitExec<CreateBranchJob>,
    GitExec<DeleteBranchJob>,
    GitExec<FastForwardJob>,
    GitExec<MergeJob>,
    GitExec<RebaseJob>,
    GitExec<RevertJob>,
    GitExec<StashDropJob>,
    GitExec<StashPopJob>,
    GitExec<StashPushJob>,
);

pub(super) struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            VmuxJobPlugin::<PrimaryGitJobs>::default(),
            VmuxJobPlugin::<ExtendedGitJobs>::default(),
        ))
        .add_systems(
            Update,
            (
                (
                    repository_jobs,
                    submit_work::<BranchFilesJob>,
                    submit_work::<DiffJob>,
                    submit_work::<StageJob>,
                    submit_work::<UnstageJob>,
                    submit_work::<DiscardJob>,
                    submit_work::<CommitJob>,
                    submit_work::<FetchJob>,
                    submit_work::<PullJob>,
                    submit_work::<PushJob>,
                    submit_work::<StageAllJob>,
                    submit_work::<HunkJob>,
                ),
                (
                    submit_work::<AmendJob>,
                    submit_work::<CheckoutCommitJob>,
                    submit_work::<CherryPickJob>,
                    submit_work::<CreateBranchJob>,
                    submit_work::<DeleteBranchJob>,
                    submit_work::<FastForwardJob>,
                    submit_work::<MergeJob>,
                    submit_work::<RebaseJob>,
                    submit_work::<RevertJob>,
                    submit_work::<StashDropJob>,
                    submit_work::<StashPopJob>,
                    submit_work::<StashPushJob>,
                ),
            )
                .chain()
                .in_set(JobPhaseSet::Start),
        )
        .add_systems(
            Update,
            (
                (
                    apply_work::<BranchFilesJob>,
                    apply_work::<DiffJob>,
                    apply_work::<StageJob>,
                    apply_work::<UnstageJob>,
                    apply_work::<DiscardJob>,
                    apply_work::<CommitJob>,
                    apply_work::<FetchJob>,
                    apply_work::<PullJob>,
                    apply_work::<PushJob>,
                    apply_work::<StageAllJob>,
                    apply_work::<HunkJob>,
                ),
                (
                    apply_work::<AmendJob>,
                    apply_work::<CheckoutCommitJob>,
                    apply_work::<CherryPickJob>,
                    apply_work::<CreateBranchJob>,
                    apply_work::<DeleteBranchJob>,
                    apply_work::<FastForwardJob>,
                    apply_work::<MergeJob>,
                    apply_work::<RebaseJob>,
                    apply_work::<RevertJob>,
                    apply_work::<StashDropJob>,
                    apply_work::<StashPopJob>,
                    apply_work::<StashPushJob>,
                ),
            )
                .in_set(JobPhaseSet::Poll),
        );
    }
}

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

    fn ready(&self) -> Vec<(Entity, J)> {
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

fn repository_jobs(jobs: PendingGitJobs<RepositoryJob>, mut commands: Commands) {
    for (entity, _) in jobs.ready() {
        commands.trigger(RepositoryReadRequest { entity });
    }
}

fn submit_work<W: GitWork>(jobs: PendingGitJobs<W>, mut commands: Commands) {
    let batch: Vec<(Entity, W, Option<GitRepository>)> = if W::requires_repository() {
        jobs.ready_with_repository()
            .into_iter()
            .map(|(entity, work, repository)| (entity, work, Some(repository)))
            .collect()
    } else {
        jobs.ready()
            .into_iter()
            .map(|(entity, work)| (entity, work, None))
            .collect()
    };
    for (entity, work, repository) in batch {
        let mut entity_commands = commands.entity(entity);
        if !jobs.has_operation(entity) {
            entity_commands.insert(Operation::bundle("git.read").expect("valid git read kind"));
        }
        entity_commands.insert((GitJobRunning, JobRequest(GitExec::new(work, repository))));
    }
}

type CompletedWork<'w, 's, W> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<GitExec<W>>,
        Has<GitJobRetired>,
    ),
>;

fn apply_work<W: GitWork>(mut jobs: CompletedWork<W>, mut commands: Commands) {
    for (entity, result, retired) in &mut jobs {
        if retired {
            commands.entity(entity).remove::<(
                GitJobRunning,
                GitJobRetired,
                GitRepository,
                OperationRetained,
                JobResult<GitExec<W>>,
            )>();
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, OperationRetained, JobResult<GitExec<W>>)>();
        match &result.0 {
            Ok(_) => {
                let placeholder = Err(String::new());
                if let Ok(output) = std::mem::replace(&mut result.into_inner().0, placeholder) {
                    entity_commands.insert(output);
                }
            }
            Err(message) => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: message.clone(),
                }));
            }
        }
    }
}
