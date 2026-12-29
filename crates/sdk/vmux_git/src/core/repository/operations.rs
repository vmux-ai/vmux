use std::path::Path;

use crate::core::command::GitCommand;
use crate::core::parse;
#[cfg(any(feature = "ui", test))]
use crate::core::worktree::CheckoutInfo;

use super::diff_spool::DiffText;
use super::{GitError, GitRepositoryCmd};

#[derive(Clone, Copy)]
pub struct WorkingTreeOperations<'a>(pub &'a Path);

impl WorkingTreeOperations<'_> {
    pub fn apply_hunk(self, file: &Path, index: u32, accept: bool) -> Result<(), GitError> {
        let target = GitRepositoryCmd(self.0).relative_path(file);
        let diff = DiffText::try_from((self.0, target.as_path(), false, 0))?.0;
        if diff.trim().is_empty() {
            return Err(GitError("no unstaged changes for this file".into()));
        }
        let (header, hunks) = parse::HunkPatches::parse(&diff).into();
        let body = hunks
            .get(index as usize)
            .ok_or_else(|| GitError("hunk index out of range".into()))?;
        GitRepositoryCmd(self.0).apply_patch(&format!("{header}{body}"), !accept)
    }

    pub fn stage(self, file: &Path) -> Result<(), GitError> {
        GitRepositoryCmd(self.0).file_operation(file, &["add", "--"])
    }

    pub fn unstage(self, file: &Path) -> Result<(), GitError> {
        match GitRepositoryCmd(self.0).file_operation(file, &["restore", "--staged", "--"]) {
            Ok(()) => Ok(()),
            Err(error) => {
                let (_, _, has_head) =
                    GitCommand::read(self.0, &["rev-parse", "--verify", "HEAD"])?;
                if has_head {
                    return Err(error);
                }
                GitRepositoryCmd(self.0).file_operation(file, &["rm", "--cached", "--"])
            }
        }
    }

    pub fn discard(self, file: &Path) -> Result<(), GitError> {
        GitRepositoryCmd(self.0).file_operation(file, &["restore", "--"])
    }

    pub fn commit(self, message: &str) -> Result<(), GitError> {
        GitRepositoryCmd(self.0)
            .run(&["commit", "-m", message])
            .map(drop)
    }

    pub fn fetch(self) -> Result<(), GitError> {
        GitRepositoryCmd(self.0)
            .run(&["fetch", "--prune"])
            .map(drop)
    }

    pub fn pull(self) -> Result<(), GitError> {
        GitRepositoryCmd(self.0)
            .run(&["pull", "--ff-only"])
            .map(drop)
    }

    pub fn push(self) -> Result<(), GitError> {
        GitRepositoryCmd(self.0).run(&["push"]).map(drop)
    }

    pub fn stage_all(self) -> Result<(), GitError> {
        GitRepositoryCmd(self.0).run(&["add", "--all"]).map(drop)
    }
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, Copy)]
pub(crate) struct GitRepositoryActions<'a>(pub(crate) &'a Path);

#[cfg(any(feature = "ui", test))]
impl GitRepositoryActions<'_> {
    #[cfg(feature = "ui")]
    pub(crate) fn amend(&self) -> Result<String, GitError> {
        GitRepositoryCmd(self.0).operation(&["commit", "--amend", "--no-edit"])
    }

    #[cfg(feature = "ui")]
    pub(crate) fn checkout_commit(&self, commit: &str) -> Result<String, GitError> {
        let commit = GitRepositoryCmd(self.0).revision(commit)?;
        GitRepositoryCmd(self.0).operation(&["switch", "--detach", "--", commit])
    }

    pub(crate) fn cherry_pick(&self, commit: &str) -> Result<String, GitError> {
        let commit = GitRepositoryCmd(self.0).revision(commit)?;
        GitRepositoryCmd(self.0).operation(&["cherry-pick", "--", commit])
    }

    pub(crate) fn create_branch(
        &self,
        branch: &str,
        start_point: &str,
    ) -> Result<String, GitError> {
        let checkout = CheckoutInfo::try_from(self.0)?;
        if branch.is_empty() || branch.trim() != branch {
            return Err(GitError(
                "branch name is empty or has surrounding whitespace".to_string(),
            ));
        }
        let (stdout, stderr, ok) =
            GitCommand::run(&checkout.root, &["check-ref-format", "--branch", branch])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let start_point = GitRepositoryCmd(self.0).revision(start_point)?;
        GitRepositoryCmd(self.0).operation(&["branch", "--", branch, start_point])
    }

    pub(crate) fn delete_branch(&self, branch: &str) -> Result<String, GitError> {
        GitRepositoryCmd(self.0).operation(&["branch", "-d", "--", branch])
    }

    pub(crate) fn fast_forward(&self, branch: &str) -> Result<String, GitError> {
        let branch = GitRepositoryCmd(self.0).revision(branch)?;
        GitRepositoryCmd(self.0).operation(&["merge", "--ff-only", "--", branch])
    }

    pub(crate) fn merge(&self, branch: &str) -> Result<String, GitError> {
        let branch = GitRepositoryCmd(self.0).revision(branch)?;
        GitRepositoryCmd(self.0).operation(&["merge", "--no-edit", "--", branch])
    }

    pub(crate) fn rebase(&self, branch: &str) -> Result<String, GitError> {
        let branch = GitRepositoryCmd(self.0).revision(branch)?;
        GitRepositoryCmd(self.0).operation(&["rebase", "--", branch])
    }

    pub(crate) fn revert(&self, commit: &str) -> Result<String, GitError> {
        let commit = GitRepositoryCmd(self.0).revision(commit)?;
        GitRepositoryCmd(self.0).operation(&["revert", "--no-edit", "--", commit])
    }

    pub(crate) fn stash_drop(&self, reference: &str) -> Result<String, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        GitRepositoryCmd(self.0).operation(&["stash", "drop", "--", reference])
    }

    pub(crate) fn stash_pop(&self, reference: &str) -> Result<String, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        GitRepositoryCmd(self.0).operation(&["stash", "pop", "--", reference])
    }

    pub(crate) fn stash_push(&self) -> Result<String, GitError> {
        GitRepositoryCmd(self.0).operation(&["stash", "push", "--include-untracked"])
    }
}
