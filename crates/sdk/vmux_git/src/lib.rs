use sha2::Digest;

pub use core::{
    GitError, Repository, RepositoryDiff, RepositoryQuery, RepositorySnapshot,
    WorkingTreeOperations,
};
pub use file_git::{DiffSource, FileGit};
#[cfg(feature = "ui")]
pub use host::{
    GIT_COMMAND_IDS, GitReviewPlugin, RepositoryDirectoryPickRequest, RepositoryDirectoryPicked,
};
pub use host::{
    GitPlugin, GitTask, RepoInfoCache, RepoInfoCached, RepoInfoLeaseReleased,
    RepoInfoPathsObserved, RepoInfoSnapshot, RepositoryProvisionCompleted,
    RepositoryProvisionOperation, RepositoryProvisionRequest, RepositorySource, Runtime,
};
pub use routes::{
    AttachedRouteMatch, BuiltRoute, CommandInvocation, DEFAULT_ROUTE_PREFIX, DEFAULT_ROUTE_SCHEME,
    NormalizedLegacyRoute, ParsedRoute, RouteCodec, RouteMatch, UiRoutes,
};

pub mod event;
pub mod review;
pub mod state;
#[cfg(feature = "ui")]
pub mod ui;
pub mod windows_exec;
pub mod worktree;

mod core;
mod file_git;
mod host;
mod platform;
mod routes;
mod storage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLines(pub Vec<event::DiffLine>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffAnchor(pub String);

impl From<&[u8]> for DiffAnchor {
    fn from(path: &[u8]) -> Self {
        Self(format!("diff-{:x}", sha2::Sha256::digest(path)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_hash_matches_githubs_pull_request_diff_anchor() {
        assert_eq!(
            DiffAnchor::from(b".github/workflows/ci.yml".as_slice()).0,
            "diff-b803fcb7f17ed9235f1e5cb1fcd2f5d3b2838429d4368ae4c57ce4436577f03f"
        );
    }
}
