use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::Lane;

use crate::core::repository::{BranchFiles, WorkingTreeOperations};
use crate::event::GitOperationError;

use super::super::super::job::{
    BranchFilesJob, CommitJob, DiffJob, DiscardJob, FetchJob, HunkJob, PullJob, PushJob,
    StageAllJob, StageJob, UnstageJob,
};
use super::super::super::repository::Repository;
use super::super::{BranchFilesOutput, DiffOutput, GitJob, JobPhaseSet, OperationOutput};
use super::{
    BranchFilesTask, DiffTask, OperationTask, PendingJobData, QueueOwnerData, ReadyCandidate,
    SpawnGitTask,
};

pub(super) struct WorkingTreeStartPlugin;

impl Plugin for WorkingTreeStartPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                branch_files,
                diff,
                stage,
                unstage,
                discard,
                commit,
                fetch,
                pull,
                push,
                stage_all,
                hunk,
            )
                .in_set(JobPhaseSet::Start),
        );
    }
}

fn branch_files(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<BranchFilesJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: BranchFilesTask,
            run: move || BranchFilesOutput {
                generation: job.generation,
                reference: job.reference.clone(),
                result: BranchFiles(&repository.0)
                    .catalog(&job.reference)
                    .map_err(|error| GitOperationError { message: error.0 }),
            },
        });
    }
}

fn diff(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<DiffJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: DiffTask,
            run: move || DiffOutput::from((&repository, job)),
        });
    }
}

fn stage(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<StageJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: OperationTask,
            run: move || match WorkingTreeOperations::try_from((
                repository.0.as_path(),
                ["add", "--"].as_slice(),
                job.path.as_path(),
            )) {
                Ok(_) => {
                    OperationOutput::success_with_status(&repository, &job.path, "stage", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "stage", error),
            },
        });
    }
}

fn unstage(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<UnstageJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: OperationTask,
            run: move || match WorkingTreeOperations::try_from((
                repository.0.as_path(),
                job.path.as_path(),
            )) {
                Ok(_) => {
                    OperationOutput::success_with_status(&repository, &job.path, "unstage", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "unstage", error),
            },
        });
    }
}

fn discard(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<DiscardJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: OperationTask,
            run: move || match WorkingTreeOperations::try_from((
                repository.0.as_path(),
                ["restore", "--"].as_slice(),
                job.path.as_path(),
            )) {
                Ok(_) => {
                    OperationOutput::success_with_status(&repository, &job.path, "discard", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "discard", error),
            },
        });
    }
}

fn stage_all(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<StageAllJob>, With<GitJob>>,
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
        let Some(job) = item.job.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Short,
            wrap: OperationTask,
            run: move || match Repository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations::try_from((
                    repository.0.as_path(),
                    ["add", "--all"].as_slice(),
                )) {
                    Ok(_) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "stage all",
                        "staged",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "stage all", error),
                },
                Err(error) => OperationOutput::failure(job.path, "stage all", error),
            },
        });
    }
}

fn hunk(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<HunkJob>, With<GitJob>>,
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
            lane: Lane::Short,
            wrap: OperationTask,
            run: move || match WorkingTreeOperations::try_from((
                repository.0.as_path(),
                job.path.as_path(),
                job.hunk,
                job.accept,
            )) {
                Ok(_) => OperationOutput::success_with_status(
                    &repository,
                    &job.path,
                    if job.accept { "accept" } else { "reject" },
                    "ok",
                ),
                Err(error) => OperationOutput::failure(&repository.0, "hunk", error),
            },
        });
    }
}

fn commit(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<CommitJob>, With<GitJob>>,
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
        let Some(job) = item.job.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || match Repository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations::try_from((
                    repository.0.as_path(),
                    ["commit", "-m", job.message.as_str()].as_slice(),
                )) {
                    Ok(_) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "commit",
                        "committed",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "commit", error),
                },
                Err(error) => OperationOutput::failure(job.path, "commit", error),
            },
        });
    }
}

fn fetch(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<FetchJob>, With<GitJob>>,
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
        let Some(job) = item.job.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || match Repository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations::try_from((
                    repository.0.as_path(),
                    ["fetch", "--prune"].as_slice(),
                )) {
                    Ok(_) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "fetch",
                        "fetched",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "fetch", error),
                },
                Err(error) => OperationOutput::failure(job.path, "fetch", error),
            },
        });
    }
}

fn pull(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<PullJob>, With<GitJob>>,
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
        let Some(job) = item.job.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || match Repository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations::try_from((
                    repository.0.as_path(),
                    ["pull", "--ff-only"].as_slice(),
                )) {
                    Ok(_) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "pull",
                        "pulled",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "pull", error),
                },
                Err(error) => OperationOutput::failure(job.path, "pull", error),
            },
        });
    }
}

fn push(
    queues: Query<QueueOwnerData>,
    jobs: Query<PendingJobData<PushJob>, With<GitJob>>,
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
        let Some(job) = item.job.cloned() else {
            continue;
        };
        started += 1;
        commands.queue(SpawnGitTask {
            entity,
            lane: Lane::Process,
            wrap: OperationTask,
            run: move || match Repository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations::try_from((
                    repository.0.as_path(),
                    ["push"].as_slice(),
                )) {
                    Ok(_) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "push",
                        "pushed",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "push", error),
                },
                Err(error) => OperationOutput::failure(job.path, "push", error),
            },
        });
    }
}
