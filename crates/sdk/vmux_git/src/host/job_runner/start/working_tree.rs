use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;
use vmux_job::Lane;

use crate::core::repository::{BranchFiles, WorkingTreeOperations};
use crate::event::GitOperationError;

use super::super::super::job::{
    BranchFilesJob, CommitJob, DiffJob, DiscardJob, FetchJob, HunkJob, PullJob, PushJob,
    StageAllJob, StageJob, UnstageJob,
};
use super::super::super::repository::GitRepository;
use super::super::{BranchFilesOutput, DiffOutput, JobPhaseSet, OperationOutput};
use super::{BranchFilesTask, DiffTask, GitTaskSpawner, OperationTask, PendingGitJobs};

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

fn branch_files(jobs: PendingGitJobs<BranchFilesJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Short, BranchFilesTask, move || {
            BranchFilesOutput {
                generation: job.generation,
                reference: job.reference.clone(),
                result: BranchFiles(&repository.0)
                    .catalog(&job.reference)
                    .map_err(|error| GitOperationError { message: error.0 }),
            }
        });
    }
}

fn diff(jobs: PendingGitJobs<DiffJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(entity, Lane::Short, DiffTask, move || {
            DiffOutput::from((&repository, job))
        });
    }
}

fn stage(jobs: PendingGitJobs<StageJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(
            entity,
            Lane::Short,
            OperationTask,
            move || match WorkingTreeOperations(&repository.0).stage(&job.path) {
                Ok(()) => {
                    OperationOutput::success_with_status(&repository, &job.path, "stage", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "stage", error),
            },
        );
    }
}

fn unstage(jobs: PendingGitJobs<UnstageJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(
            entity,
            Lane::Short,
            OperationTask,
            move || match WorkingTreeOperations(&repository.0).unstage(&job.path) {
                Ok(()) => {
                    OperationOutput::success_with_status(&repository, &job.path, "unstage", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "unstage", error),
            },
        );
    }
}

fn discard(jobs: PendingGitJobs<DiscardJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(
            entity,
            Lane::Short,
            OperationTask,
            move || match WorkingTreeOperations(&repository.0).discard(&job.path) {
                Ok(()) => {
                    OperationOutput::success_with_status(&repository, &job.path, "discard", "ok")
                }
                Err(error) => OperationOutput::failure(&repository.0, "discard", error),
            },
        );
    }
}

fn stage_all(jobs: PendingGitJobs<StageAllJob>, mut spawner: GitTaskSpawner) {
    for (entity, job) in jobs.ready() {
        spawner.spawn(
            entity,
            Lane::Short,
            OperationTask,
            move || match GitRepository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations(&repository.0).stage_all() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "stage all",
                        "staged",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "stage all", error),
                },
                Err(error) => OperationOutput::failure(job.path, "stage all", error),
            },
        );
    }
}

fn hunk(jobs: PendingGitJobs<HunkJob>, mut spawner: GitTaskSpawner) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        spawner.spawn(
            entity,
            Lane::Short,
            OperationTask,
            move || match WorkingTreeOperations(&repository.0)
                .apply_hunk(&job.path, job.hunk, job.accept)
            {
                Ok(()) => OperationOutput::success_with_status(
                    &repository,
                    &job.path,
                    if job.accept { "accept" } else { "reject" },
                    "ok",
                ),
                Err(error) => OperationOutput::failure(&repository.0, "hunk", error),
            },
        );
    }
}

fn commit(jobs: PendingGitJobs<CommitJob>, mut spawner: GitTaskSpawner) {
    for (entity, job) in jobs.ready() {
        spawner.spawn(
            entity,
            Lane::Process,
            OperationTask,
            move || match GitRepository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations(&repository.0).commit(&job.message) {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "commit",
                        "committed",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "commit", error),
                },
                Err(error) => OperationOutput::failure(job.path, "commit", error),
            },
        );
    }
}

fn fetch(jobs: PendingGitJobs<FetchJob>, mut spawner: GitTaskSpawner) {
    for (entity, job) in jobs.ready() {
        spawner.spawn(
            entity,
            Lane::Process,
            OperationTask,
            move || match GitRepository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations(&repository.0).fetch() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "fetch",
                        "fetched",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "fetch", error),
                },
                Err(error) => OperationOutput::failure(job.path, "fetch", error),
            },
        );
    }
}

fn pull(jobs: PendingGitJobs<PullJob>, mut spawner: GitTaskSpawner) {
    for (entity, job) in jobs.ready() {
        spawner.spawn(
            entity,
            Lane::Process,
            OperationTask,
            move || match GitRepository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations(&repository.0).pull() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "pull",
                        "pulled",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "pull", error),
                },
                Err(error) => OperationOutput::failure(job.path, "pull", error),
            },
        );
    }
}

fn push(jobs: PendingGitJobs<PushJob>, mut spawner: GitTaskSpawner) {
    for (entity, job) in jobs.ready() {
        spawner.spawn(
            entity,
            Lane::Process,
            OperationTask,
            move || match GitRepository::discover(&job.path) {
                Ok(repository) => match WorkingTreeOperations(&repository.0).push() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "push",
                        "pushed",
                    ),
                    Err(error) => OperationOutput::failure(&repository.0, "push", error),
                },
                Err(error) => OperationOutput::failure(job.path, "push", error),
            },
        );
    }
}
