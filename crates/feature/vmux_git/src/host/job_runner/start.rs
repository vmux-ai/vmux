use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};

use crate::event::GitOperationError;

use super::super::job::{
    AmendJob, BranchFilesJob, CheckoutCommitJob, CherryPickJob, CommitJob, CreateBranchJob,
    DeleteBranchJob, DiffJob, DiscardJob, FastForwardJob, FetchJob, GitReadJob, HunkJob, MergeJob,
    PullJob, PushJob, RebaseJob, RepositoryJob, RevertJob, StageAllJob, StageJob, StashDropJob,
    StashPopJob, StashPushJob, UnstageJob,
};
use super::super::read::RepositoryReadRequest;
use super::super::repository::GitRepository;
use super::super::runtime::GitRuntime;
use super::{
    BranchFilesOutput, DiffOutput, GitJob, GitJobRunning, GitJobTask, GitJobs, JobPhaseSet,
    OperationOutput,
};

pub(super) struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    repository_jobs,
                    branch_files_jobs,
                    diff_jobs,
                    stage_jobs,
                    unstage_jobs,
                    discard_jobs,
                    commit_jobs,
                    fetch_jobs,
                    pull_jobs,
                    push_jobs,
                    stage_all_jobs,
                    hunk_jobs,
                ),
                (
                    amend_jobs,
                    checkout_commit_jobs,
                    cherry_pick_jobs,
                    create_branch_jobs,
                    delete_branch_jobs,
                    fast_forward_jobs,
                    merge_jobs,
                    rebase_jobs,
                    revert_jobs,
                    stash_drop_jobs,
                    stash_pop_jobs,
                    stash_push_jobs,
                ),
            )
                .chain()
                .in_set(JobPhaseSet::Start),
        );
    }
}

#[derive(SystemParam)]
pub(super) struct PendingGitJobs<'w, 's, J: Component> {
    queues: Query<'w, 's, (Entity, &'static GitJobs)>,
    pending: Query<'w, 's, &'static J>,
    owners: Query<'w, 's, &'static GitJob>,
    repositories: Query<'w, 's, &'static GitRepository>,
    running: Query<'w, 's, (), With<GitJobRunning>>,
    reads: Query<'w, 's, (), With<GitReadJob>>,
    presented: Query<'w, 's, (), With<vmux_ecs::PagePresented>>,
    transitioning: Query<'w, 's, (), With<vmux_ecs::PageTransition>>,
    keyboard_owners: Query<'w, 's, (), With<vmux_ecs::KeyboardOwner>>,
    wake: Option<Res<'w, EventLoopProxyWrapper>>,
    runtime: Res<'w, GitRuntime>,
}

impl<J: Component + Clone> PendingGitJobs<'_, '_, J> {
    pub(super) fn owner(&self, entity: Entity) -> Option<Entity> {
        self.owners.get(entity).ok().map(|job| job.webview)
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

    pub(super) fn spawn<T: Send + Sync + 'static>(
        &self,
        wake: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Option<GitJobTask<T>> {
        GitJobTask::spawn(&self.runtime, wake, run)
    }

    fn spawn_operation<T: Send + Sync + 'static>(
        &self,
        wake: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Option<GitJobTask<T>> {
        self.runtime
            .spawn_operation(wake, run)
            .map(|task| GitJobTask { task })
    }

    fn ready(
        &self,
    ) -> Vec<(
        Entity,
        J,
        Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
    )> {
        let wake = self.wake.as_deref().map(|wake| (**wake).clone());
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
            ready.push((entity, job.clone(), wake.clone()));
        }
        ready
    }

    pub(super) fn ready_with_repository(
        &self,
    ) -> Vec<(
        Entity,
        J,
        GitRepository,
        Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
    )> {
        let wake = self.wake.as_deref().map(|wake| (**wake).clone());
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
            ready.push((entity, job.clone(), repository.clone(), wake.clone()));
        }
        ready
    }
}

fn repository_jobs(jobs: PendingGitJobs<RepositoryJob>, mut commands: Commands) {
    for (entity, _, _) in jobs.ready() {
        commands.trigger(RepositoryReadRequest { entity });
    }
}

fn branch_files_jobs(jobs: PendingGitJobs<BranchFilesJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || BranchFilesOutput {
            generation: job.generation,
            reference: job.reference.clone(),
            result: repository
                .branch_files_catalog(&job.reference)
                .map_err(|error| GitOperationError { message: error.0 }),
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn diff_jobs(jobs: PendingGitJobs<DiffJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || DiffOutput::read(job, &repository)) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn stage_jobs(jobs: PendingGitJobs<StageJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || match repository.stage(&job.path) {
            Ok(()) => OperationOutput::success_with_status(&repository, &job.path, "stage", "ok"),
            Err(error) => OperationOutput::failure(repository.path(), "stage", error),
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn unstage_jobs(jobs: PendingGitJobs<UnstageJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || match repository.unstage(&job.path) {
            Ok(()) => OperationOutput::success_with_status(&repository, &job.path, "unstage", "ok"),
            Err(error) => OperationOutput::failure(repository.path(), "unstage", error),
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn discard_jobs(jobs: PendingGitJobs<DiscardJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || match repository.discard(&job.path) {
            Ok(()) => OperationOutput::success_with_status(&repository, &job.path, "discard", "ok"),
            Err(error) => OperationOutput::failure(repository.path(), "discard", error),
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn commit_jobs(jobs: PendingGitJobs<CommitJob>, mut commands: Commands) {
    for (entity, job, wake) in jobs.ready() {
        let Some(task) =
            jobs.spawn_operation(wake, move || match GitRepository::discover(&job.path) {
                Ok(repository) => match repository.commit(&job.message) {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "commit",
                        "committed",
                    ),
                    Err(error) => OperationOutput::failure(repository.path(), "commit", error),
                },
                Err(error) => OperationOutput::failure(job.path, "commit", error),
            })
        else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn fetch_jobs(jobs: PendingGitJobs<FetchJob>, mut commands: Commands) {
    for (entity, job, wake) in jobs.ready() {
        let Some(task) =
            jobs.spawn_operation(wake, move || match GitRepository::discover(&job.path) {
                Ok(repository) => match repository.fetch() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "fetch",
                        "fetched",
                    ),
                    Err(error) => OperationOutput::failure(repository.path(), "fetch", error),
                },
                Err(error) => OperationOutput::failure(job.path, "fetch", error),
            })
        else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn pull_jobs(jobs: PendingGitJobs<PullJob>, mut commands: Commands) {
    for (entity, job, wake) in jobs.ready() {
        let Some(task) =
            jobs.spawn_operation(wake, move || match GitRepository::discover(&job.path) {
                Ok(repository) => match repository.pull() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "pull",
                        "pulled",
                    ),
                    Err(error) => OperationOutput::failure(repository.path(), "pull", error),
                },
                Err(error) => OperationOutput::failure(job.path, "pull", error),
            })
        else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn push_jobs(jobs: PendingGitJobs<PushJob>, mut commands: Commands) {
    for (entity, job, wake) in jobs.ready() {
        let Some(task) =
            jobs.spawn_operation(wake, move || match GitRepository::discover(&job.path) {
                Ok(repository) => match repository.push() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &job.path,
                        "push",
                        "pushed",
                    ),
                    Err(error) => OperationOutput::failure(repository.path(), "push", error),
                },
                Err(error) => OperationOutput::failure(job.path, "push", error),
            })
        else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn stage_all_jobs(jobs: PendingGitJobs<StageAllJob>, mut commands: Commands) {
    for (entity, job, wake) in jobs.ready() {
        let Some(task) = jobs.spawn(wake, move || match GitRepository::discover(&job.path) {
            Ok(repository) => match repository.stage_all() {
                Ok(()) => OperationOutput::success_with_status(
                    &repository,
                    &job.path,
                    "stage all",
                    "staged",
                ),
                Err(error) => OperationOutput::failure(repository.path(), "stage all", error),
            },
            Err(error) => OperationOutput::failure(job.path, "stage all", error),
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn hunk_jobs(jobs: PendingGitJobs<HunkJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn(wake, move || {
            match repository.apply_hunk(&job.path, job.hunk, job.accept) {
                Ok(()) => OperationOutput::success_with_status(
                    &repository,
                    &job.path,
                    if job.accept { "accept" } else { "reject" },
                    "ok",
                ),
                Err(error) => OperationOutput::failure(repository.path(), "hunk", error),
            }
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn amend_jobs(jobs: PendingGitJobs<AmendJob>, mut commands: Commands) {
    for (entity, _, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(&repository, "amend", repository.amend())
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn checkout_commit_jobs(jobs: PendingGitJobs<CheckoutCommitJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "checkout commit",
                repository.checkout_commit(&job.commit),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn cherry_pick_jobs(jobs: PendingGitJobs<CherryPickJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "cherry-pick",
                repository.cherry_pick(&job.commit),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn create_branch_jobs(jobs: PendingGitJobs<CreateBranchJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "new branch",
                repository.create_branch(&job.branch, &job.start_point),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn delete_branch_jobs(jobs: PendingGitJobs<DeleteBranchJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "delete branch",
                repository.delete_branch(&job.branch),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn fast_forward_jobs(jobs: PendingGitJobs<FastForwardJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "fast-forward",
                repository.fast_forward(&job.branch),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn merge_jobs(jobs: PendingGitJobs<MergeJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(&repository, "merge", repository.merge(&job.branch))
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn rebase_jobs(jobs: PendingGitJobs<RebaseJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(&repository, "rebase", repository.rebase(&job.branch))
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn revert_jobs(jobs: PendingGitJobs<RevertJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(&repository, "revert", repository.revert(&job.commit))
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn stash_drop_jobs(jobs: PendingGitJobs<StashDropJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "stash drop",
                repository.stash_drop(&job.reference),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn stash_pop_jobs(jobs: PendingGitJobs<StashPopJob>, mut commands: Commands) {
    for (entity, job, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(
                &repository,
                "stash pop",
                repository.stash_pop(&job.reference),
            )
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}

fn stash_push_jobs(jobs: PendingGitJobs<StashPushJob>, mut commands: Commands) {
    for (entity, _, repository, wake) in jobs.ready_with_repository() {
        let Some(task) = jobs.spawn_operation(wake, move || {
            OperationOutput::from_result(&repository, "stash", repository.stash_push())
        }) else {
            continue;
        };
        commands.entity(entity).insert((GitJobRunning, task));
    }
}
