pub use repository::{
    GitCatalogPage, GitError, GitRepository, RepositoryDiff, RepositoryQuery, RepositorySnapshot,
    WorkingTreeOperations,
};

pub(crate) mod command;
pub(crate) mod highlight;
pub(crate) mod parse;
pub(crate) mod repository;
pub mod worktree;
