pub use repository::{GitError, GitRepository};

pub(crate) mod git_io;
pub(crate) mod highlight;
pub(crate) mod parse;
pub(crate) mod repository;
pub mod worktree;
