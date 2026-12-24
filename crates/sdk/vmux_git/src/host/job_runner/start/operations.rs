use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;
use vmux_job::Lane;

use crate::core::repository::operations::GitRepositoryActions;

use super::super::super::job::{
    AmendJob, CheckoutCommitJob, CherryPickJob, CreateBranchJob, DeleteBranchJob, FastForwardJob,
    MergeJob, RebaseJob, RevertJob, StashDropJob, StashPopJob, StashPushJob,
};
use super::super::{JobPhaseSet, OperationOutput};
use super::{GitTaskSpawner, OperationTask, PendingGitJobs};

pub(super) struct OperationStartPlugin;

impl Plugin for OperationStartPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                amend,
                checkout_commit,
                cherry_pick,
                create_branch,
                delete_branch,
                fast_forward,
                merge,
                rebase,
                revert,
                stash_drop,
                stash_pop,
                stash_push,
            )
                .in_set(JobPhaseSet::Start),
        );
    }
}

fn amend(jobs: PendingGitJobs<AmendJob>, mut spawner: GitTaskSpawner) {
    for (entity, _, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "amend",
                GitRepositoryActions(&repository.0).amend(),
            )
        });
    }
}

fn checkout_commit(jobs: PendingGitJobs<CheckoutCommitJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "checkout commit",
                GitRepositoryActions(&repository.0).checkout_commit(&job.commit),
            )
        });
    }
}

fn cherry_pick(jobs: PendingGitJobs<CherryPickJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "cherry-pick",
                GitRepositoryActions(&repository.0).cherry_pick(&job.commit),
            )
        });
    }
}

fn create_branch(jobs: PendingGitJobs<CreateBranchJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "new branch",
                GitRepositoryActions(&repository.0).create_branch(&job.branch, &job.start_point),
            )
        });
    }
}

fn delete_branch(jobs: PendingGitJobs<DeleteBranchJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "delete branch",
                GitRepositoryActions(&repository.0).delete_branch(&job.branch),
            )
        });
    }
}

fn fast_forward(jobs: PendingGitJobs<FastForwardJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "fast-forward",
                GitRepositoryActions(&repository.0).fast_forward(&job.branch),
            )
        });
    }
}

fn merge(jobs: PendingGitJobs<MergeJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "merge",
                GitRepositoryActions(&repository.0).merge(&job.branch),
            )
        });
    }
}

fn rebase(jobs: PendingGitJobs<RebaseJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "rebase",
                GitRepositoryActions(&repository.0).rebase(&job.branch),
            )
        });
    }
}

fn revert(jobs: PendingGitJobs<RevertJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "revert",
                GitRepositoryActions(&repository.0).revert(&job.commit),
            )
        });
    }
}

fn stash_drop(jobs: PendingGitJobs<StashDropJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "stash drop",
                GitRepositoryActions(&repository.0).stash_drop(&job.reference),
            )
        });
    }
}

fn stash_pop(jobs: PendingGitJobs<StashPopJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "stash pop",
                GitRepositoryActions(&repository.0).stash_pop(&job.reference),
            )
        });
    }
}

fn stash_push(jobs: PendingGitJobs<StashPushJob>, mut spawner: GitTaskSpawner) {
    for (entity, _, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Process, OperationTask, move || {
            OperationOutput::from_result(
                &repository,
                "stash",
                GitRepositoryActions(&repository.0).stash_push(),
            )
        });
    }
}
