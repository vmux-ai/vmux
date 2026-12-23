use std::sync::Arc;

use vmux_job::Job;

use crate::core::repository::{GitCatalogPage, GitCatalogSnapshot, RepositoryExt};
use crate::event::{GitCatalog, GitOperationError};

use super::super::job::CatalogJob;
use super::super::repository::GitRepository;
use super::catalog::{CatalogOutput, CatalogSnapshotOutput};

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
            result: GitCatalogPage::load(
                self.repository.path(),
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
        let result =
            GitCatalogSnapshot::load(self.repository.path(), self.catalog, &self.current_branch)
                .map_err(|error| GitOperationError { message: error.0 })
                .and_then(|snapshot| {
                    snapshot.ok_or_else(|| GitOperationError {
                        message: "catalog does not support snapshots".into(),
                    })
                });
        CatalogSnapshotOutput(result.map(Arc::new))
    }
}
