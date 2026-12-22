pub use repository::{
    GitError, GitRepository, RepositoryDiffExt, RepositoryExt, RepositoryOperations,
    RepositorySnapshotExt,
};

pub(crate) mod command;
pub(crate) mod highlight;
pub(crate) mod parse;
pub(crate) mod repository;
pub mod worktree;
