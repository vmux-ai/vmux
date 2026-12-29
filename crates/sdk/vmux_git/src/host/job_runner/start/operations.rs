use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::Lane;

use crate::core::repository::operations::GitRepositoryActions;

use super::super::super::job::{
    AmendJob, CheckoutCommitJob, CherryPickJob, CreateBranchJob, DeleteBranchJob, FastForwardJob,
    MergeJob, RebaseJob, RevertJob, StashDropJob, StashPopJob, StashPushJob,
};
use super::super::{GitJob, JobPhaseSet, OperationOutput};
use super::{OperationTask, PendingJobData, QueueOwnerData, ReadyCandidate, SpawnGitTask};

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

fn amend(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<AmendJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let Some(repository) = item.repository.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "amend",
                    GitRepositoryActions(&repository.0).amend(),
                )
            },
        });
    }
}

fn checkout_commit(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<CheckoutCommitJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "checkout commit",
                    GitRepositoryActions(&repository.0).checkout_commit(&job.commit),
                )
            },
        });
    }
}

fn cherry_pick(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<CherryPickJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "cherry-pick",
                    GitRepositoryActions(&repository.0).cherry_pick(&job.commit),
                )
            },
        });
    }
}

fn create_branch(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<CreateBranchJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "new branch",
                    GitRepositoryActions(&repository.0)
                        .create_branch(&job.branch, &job.start_point),
                )
            },
        });
    }
}

fn delete_branch(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<DeleteBranchJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "delete branch",
                    GitRepositoryActions(&repository.0).delete_branch(&job.branch),
                )
            },
        });
    }
}

fn fast_forward(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<FastForwardJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "fast-forward",
                    GitRepositoryActions(&repository.0).fast_forward(&job.branch),
                )
            },
        });
    }
}

fn merge(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<MergeJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "merge",
                    GitRepositoryActions(&repository.0).merge(&job.branch),
                )
            },
        });
    }
}

fn rebase(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<RebaseJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "rebase",
                    GitRepositoryActions(&repository.0).rebase(&job.branch),
                )
            },
        });
    }
}

fn revert(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<RevertJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "revert",
                    GitRepositoryActions(&repository.0).revert(&job.commit),
                )
            },
        });
    }
}

fn stash_drop(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<StashDropJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "stash drop",
                    GitRepositoryActions(&repository.0).stash_drop(&job.reference),
                )
            },
        });
    }
}

fn stash_pop(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<StashPopJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let (Some(job), Some(repository)) = (item.job.cloned(), item.repository.cloned()) else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "stash pop",
                    GitRepositoryActions(&repository.0).stash_pop(&job.reference),
                )
            },
        });
    }
}

fn stash_push(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<StashPushJob>, With<GitJob>>,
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
        let Ok(item) = jobs.get(entity) else {
            continue;
        };
        let Some(repository) = item.repository.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || {
                OperationOutput::from_result(
                    &repository,
                    "stash",
                    GitRepositoryActions(&repository.0).stash_push(),
                )
            },
        });
    }
}
