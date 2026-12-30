use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::Lane;

use crate::core::repository::operations::{CreatedBranch, GitOperationOutput};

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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["commit", "--amend", "--no-edit"].as_slice(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["switch", "--detach", "--"].as_slice(),
                        job.commit.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["cherry-pick", "--"].as_slice(),
                        job.commit.as_str(),
                    ))
                    .map(|output| output.0),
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
                    CreatedBranch::try_from((
                        repository.0.as_path(),
                        job.branch.as_str(),
                        job.start_point.as_str(),
                    ))
                    .map(|created| created.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["branch", "-d", "--", job.branch.as_str()].as_slice(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["merge", "--ff-only", "--"].as_slice(),
                        job.branch.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["merge", "--no-edit", "--"].as_slice(),
                        job.branch.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["rebase", "--"].as_slice(),
                        job.branch.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["revert", "--no-edit", "--"].as_slice(),
                        job.commit.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["stash", "drop", "--"].as_slice(),
                        job.reference.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["stash", "pop", "--"].as_slice(),
                        job.reference.as_str(),
                    ))
                    .map(|output| output.0),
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
                    GitOperationOutput::try_from((
                        repository.0.as_path(),
                        ["stash", "push", "--include-untracked"].as_slice(),
                    ))
                    .map(|output| output.0),
                )
            },
        });
    }
}
