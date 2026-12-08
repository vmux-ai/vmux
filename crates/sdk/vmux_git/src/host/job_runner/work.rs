use std::sync::Arc;

use bevy_ecs::prelude::Component;
use vmux_job::{Job, Lane};

use crate::event::{GitCatalog, GitOperationError};

use super::super::job::{
    AmendJob, BranchFilesJob, CatalogJob, CheckoutCommitJob, CherryPickJob, CommitJob,
    CreateBranchJob, DeleteBranchJob, DiffJob, DiscardJob, FastForwardJob, FetchJob, HunkJob,
    MergeJob, PullJob, PushJob, RebaseJob, RevertJob, StageAllJob, StageJob, StashDropJob,
    StashPopJob, StashPushJob, UnstageJob,
};
use super::super::repository::GitRepository;
use super::catalog::{CatalogOutput, CatalogSnapshotOutput};
use super::{BranchFilesOutput, DiffOutput, OperationOutput};

pub(super) trait GitWork: Component + Clone + Send + Sync + 'static {
    type Output: Component + Send + Sync + 'static;

    fn lane(&self) -> Lane {
        Lane::Short
    }

    fn requires_repository() -> bool {
        true
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output;
}

#[derive(Clone)]
pub(super) struct GitExec<W: GitWork> {
    work: W,
    repository: Option<GitRepository>,
}

impl<W: GitWork> GitExec<W> {
    pub(super) fn new(work: W, repository: Option<GitRepository>) -> Self {
        Self { work, repository }
    }
}

impl<W: GitWork> Job for GitExec<W> {
    type Output = W::Output;

    fn run(self) -> Self::Output {
        self.work.execute(self.repository)
    }

    fn lane(&self) -> Lane {
        self.work.lane()
    }
}

#[derive(Clone)]
pub(super) struct CatalogPageExec {
    pub(super) job: CatalogJob,
    pub(super) repository: GitRepository,
    pub(super) repo_root: String,
}

impl Job for CatalogPageExec {
    type Output = CatalogOutput;

    fn run(self) -> Self::Output {
        CatalogOutput {
            catalog: self.job.catalog,
            repo_root: self.repo_root,
            offset: self.job.offset,
            revision: self.job.revision,
            generation: self.job.generation,
            result: crate::core::repository::GitRepositoryCatalog(&self.repository)
                .catalog_page(
                    self.job.catalog,
                    &self.job.current_branch,
                    self.job.offset,
                    self.job.limit,
                )
                .map_err(|error| GitOperationError { message: error.0 }),
        }
    }
}

#[derive(Clone)]
pub(super) struct CatalogSnapshotExec {
    pub(super) catalog: GitCatalog,
    pub(super) current_branch: String,
    pub(super) repository: GitRepository,
}

impl Job for CatalogSnapshotExec {
    type Output = CatalogSnapshotOutput;

    fn run(self) -> Self::Output {
        let result = crate::core::repository::GitRepositoryCatalog(&self.repository)
            .catalog_snapshot(self.catalog, &self.current_branch)
            .map_err(|error| GitOperationError { message: error.0 })
            .and_then(|snapshot| {
                snapshot.ok_or_else(|| GitOperationError {
                    message: "catalog does not support snapshots".into(),
                })
            });
        CatalogSnapshotOutput(result.map(Arc::new))
    }
}

impl GitWork for BranchFilesJob {
    type Output = BranchFilesOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("BranchFilesJob requires GitRepository");
        BranchFilesOutput {
            generation: self.generation,
            reference: self.reference.clone(),
            result: crate::core::repository::GitRepositoryOps(&repository)
                .branch_files_catalog(&self.reference)
                .map_err(|error| GitOperationError { message: error.0 }),
        }
    }
}

impl GitWork for DiffJob {
    type Output = DiffOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("DiffJob requires GitRepository");
        super::DiffOutputReader(&repository).read(self)
    }
}

impl GitWork for StageJob {
    type Output = OperationOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("StageJob requires GitRepository");
        match crate::core::repository::GitRepositoryOps(&repository).stage(&self.path) {
            Ok(()) => OperationOutput::success_with_status(&repository, &self.path, "stage", "ok"),
            Err(error) => OperationOutput::failure(
                crate::core::repository::GitRepositoryOps(&repository).path(),
                "stage",
                error,
            ),
        }
    }
}

impl GitWork for UnstageJob {
    type Output = OperationOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("UnstageJob requires GitRepository");
        match crate::core::repository::GitRepositoryOps(&repository).unstage(&self.path) {
            Ok(()) => {
                OperationOutput::success_with_status(&repository, &self.path, "unstage", "ok")
            }
            Err(error) => OperationOutput::failure(
                crate::core::repository::GitRepositoryOps(&repository).path(),
                "unstage",
                error,
            ),
        }
    }
}

impl GitWork for DiscardJob {
    type Output = OperationOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("DiscardJob requires GitRepository");
        match crate::core::repository::GitRepositoryOps(&repository).discard(&self.path) {
            Ok(()) => {
                OperationOutput::success_with_status(&repository, &self.path, "discard", "ok")
            }
            Err(error) => OperationOutput::failure(
                crate::core::repository::GitRepositoryOps(&repository).path(),
                "discard",
                error,
            ),
        }
    }
}

impl GitWork for StageAllJob {
    type Output = OperationOutput;

    fn requires_repository() -> bool {
        false
    }

    fn execute(self, _: Option<GitRepository>) -> Self::Output {
        match GitRepository::discover(&self.path) {
            Ok(repository) => {
                match crate::core::repository::GitRepositoryOps(&repository).stage_all() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &self.path,
                        "stage all",
                        "staged",
                    ),
                    Err(error) => OperationOutput::failure(
                        crate::core::repository::GitRepositoryOps(&repository).path(),
                        "stage all",
                        error,
                    ),
                }
            }
            Err(error) => OperationOutput::failure(self.path, "stage all", error),
        }
    }
}

impl GitWork for HunkJob {
    type Output = OperationOutput;

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("HunkJob requires GitRepository");
        match crate::core::repository::GitRepositoryOps(&repository).apply_hunk(
            &self.path,
            self.hunk,
            self.accept,
        ) {
            Ok(()) => OperationOutput::success_with_status(
                &repository,
                &self.path,
                if self.accept { "accept" } else { "reject" },
                "ok",
            ),
            Err(error) => OperationOutput::failure(
                crate::core::repository::GitRepositoryOps(&repository).path(),
                "hunk",
                error,
            ),
        }
    }
}

impl GitWork for CommitJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn requires_repository() -> bool {
        false
    }

    fn execute(self, _: Option<GitRepository>) -> Self::Output {
        match GitRepository::discover(&self.path) {
            Ok(repository) => {
                match crate::core::repository::GitRepositoryOps(&repository).commit(&self.message) {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &self.path,
                        "commit",
                        "committed",
                    ),
                    Err(error) => OperationOutput::failure(
                        crate::core::repository::GitRepositoryOps(&repository).path(),
                        "commit",
                        error,
                    ),
                }
            }
            Err(error) => OperationOutput::failure(self.path, "commit", error),
        }
    }
}

impl GitWork for FetchJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn requires_repository() -> bool {
        false
    }

    fn execute(self, _: Option<GitRepository>) -> Self::Output {
        match GitRepository::discover(&self.path) {
            Ok(repository) => {
                match crate::core::repository::GitRepositoryOps(&repository).fetch() {
                    Ok(()) => OperationOutput::success_with_status(
                        &repository,
                        &self.path,
                        "fetch",
                        "fetched",
                    ),
                    Err(error) => OperationOutput::failure(
                        crate::core::repository::GitRepositoryOps(&repository).path(),
                        "fetch",
                        error,
                    ),
                }
            }
            Err(error) => OperationOutput::failure(self.path, "fetch", error),
        }
    }
}

impl GitWork for PullJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn requires_repository() -> bool {
        false
    }

    fn execute(self, _: Option<GitRepository>) -> Self::Output {
        match GitRepository::discover(&self.path) {
            Ok(repository) => match crate::core::repository::GitRepositoryOps(&repository).pull() {
                Ok(()) => {
                    OperationOutput::success_with_status(&repository, &self.path, "pull", "pulled")
                }
                Err(error) => OperationOutput::failure(
                    crate::core::repository::GitRepositoryOps(&repository).path(),
                    "pull",
                    error,
                ),
            },
            Err(error) => OperationOutput::failure(self.path, "pull", error),
        }
    }
}

impl GitWork for PushJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn requires_repository() -> bool {
        false
    }

    fn execute(self, _: Option<GitRepository>) -> Self::Output {
        match GitRepository::discover(&self.path) {
            Ok(repository) => match crate::core::repository::GitRepositoryOps(&repository).push() {
                Ok(()) => {
                    OperationOutput::success_with_status(&repository, &self.path, "push", "pushed")
                }
                Err(error) => OperationOutput::failure(
                    crate::core::repository::GitRepositoryOps(&repository).path(),
                    "push",
                    error,
                ),
            },
            Err(error) => OperationOutput::failure(self.path, "push", error),
        }
    }
}

impl GitWork for AmendJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("AmendJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "amend",
            crate::core::repository::operations::GitRepositoryActions(&repository).amend(),
        )
    }
}

impl GitWork for CheckoutCommitJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("CheckoutCommitJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "checkout commit",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .checkout_commit(&self.commit),
        )
    }
}

impl GitWork for CherryPickJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("CherryPickJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "cherry-pick",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .cherry_pick(&self.commit),
        )
    }
}

impl GitWork for CreateBranchJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("CreateBranchJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "new branch",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .create_branch(&self.branch, &self.start_point),
        )
    }
}

impl GitWork for DeleteBranchJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("DeleteBranchJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "delete branch",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .delete_branch(&self.branch),
        )
    }
}

impl GitWork for FastForwardJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("FastForwardJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "fast-forward",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .fast_forward(&self.branch),
        )
    }
}

impl GitWork for MergeJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("MergeJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "merge",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .merge(&self.branch),
        )
    }
}

impl GitWork for RebaseJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("RebaseJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "rebase",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .rebase(&self.branch),
        )
    }
}

impl GitWork for RevertJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("RevertJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "revert",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .revert(&self.commit),
        )
    }
}

impl GitWork for StashDropJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("StashDropJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "stash drop",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .stash_drop(&self.reference),
        )
    }
}

impl GitWork for StashPopJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("StashPopJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "stash pop",
            crate::core::repository::operations::GitRepositoryActions(&repository)
                .stash_pop(&self.reference),
        )
    }
}

impl GitWork for StashPushJob {
    type Output = OperationOutput;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn execute(self, repository: Option<GitRepository>) -> Self::Output {
        let repository = repository.expect("StashPushJob requires GitRepository");
        OperationOutput::from_result(
            &repository,
            "stash",
            crate::core::repository::operations::GitRepositoryActions(&repository).stash_push(),
        )
    }
}
