use std::path::Path;

use crate::core::parse;
use crate::core::worktree::CheckoutInfo;

use super::{GitError, GitRepository};

impl GitRepository {
    pub fn apply_hunk(&self, file: &Path, index: u32, accept: bool) -> Result<(), GitError> {
        let target = self.relative_path(file);
        let diff = self.diff_text(&target, false, 0)?;
        if diff.trim().is_empty() {
            return Err(GitError("no unstaged changes for this file".into()));
        }
        let (header, hunks) = parse::HunkPatches::parse(&diff).into_parts();
        let body = hunks
            .get(index as usize)
            .ok_or_else(|| GitError("hunk index out of range".into()))?;
        let patch = format!("{header}{body}");
        self.apply_patch(&patch, !accept)
    }

    pub fn stage(&self, file: &Path) -> Result<(), GitError> {
        self.file_operation(file, &["add", "--"])
    }

    pub fn unstage(&self, file: &Path) -> Result<(), GitError> {
        match self.file_operation(file, &["restore", "--staged", "--"]) {
            Ok(()) => Ok(()),
            Err(error) => {
                let (_, _, has_head) =
                    crate::driver::GitCommand::read(&self.0, &["rev-parse", "--verify", "HEAD"])?;
                if has_head {
                    return Err(error);
                }
                self.file_operation(file, &["rm", "--cached", "--"])
            }
        }
    }

    pub fn discard(&self, file: &Path) -> Result<(), GitError> {
        self.file_operation(file, &["restore", "--"])
    }

    pub fn commit(&self, message: &str) -> Result<(), GitError> {
        self.run(&["commit", "-m", message]).map(drop)
    }

    pub fn fetch(&self) -> Result<(), GitError> {
        self.run(&["fetch", "--prune"]).map(drop)
    }

    pub fn pull(&self) -> Result<(), GitError> {
        self.run(&["pull", "--ff-only"]).map(drop)
    }

    pub fn push(&self) -> Result<(), GitError> {
        self.run(&["push"]).map(drop)
    }

    pub fn stage_all(&self) -> Result<(), GitError> {
        self.run(&["add", "--all"]).map(drop)
    }

    pub(crate) fn amend(&self) -> Result<String, GitError> {
        self.operation(&["commit", "--amend", "--no-edit"])
    }

    pub(crate) fn checkout_commit(&self, commit: &str) -> Result<String, GitError> {
        let commit = self.revision(commit)?;
        self.operation(&["switch", "--detach", "--", commit])
    }

    pub(crate) fn cherry_pick(&self, commit: &str) -> Result<String, GitError> {
        let commit = self.revision(commit)?;
        self.operation(&["cherry-pick", "--", commit])
    }

    pub(crate) fn create_branch(
        &self,
        branch: &str,
        start_point: &str,
    ) -> Result<String, GitError> {
        CheckoutInfo::try_from(self.0.as_path())?.validate_branch_name(branch)?;
        let start_point = self.revision(start_point)?;
        self.operation(&["branch", "--", branch, start_point])
    }

    pub(crate) fn delete_branch(&self, branch: &str) -> Result<String, GitError> {
        self.operation(&["branch", "-d", "--", branch])
    }

    pub(crate) fn fast_forward(&self, branch: &str) -> Result<String, GitError> {
        let branch = self.revision(branch)?;
        self.operation(&["merge", "--ff-only", "--", branch])
    }

    pub(crate) fn merge(&self, branch: &str) -> Result<String, GitError> {
        let branch = self.revision(branch)?;
        self.operation(&["merge", "--no-edit", "--", branch])
    }

    pub(crate) fn rebase(&self, branch: &str) -> Result<String, GitError> {
        let branch = self.revision(branch)?;
        self.operation(&["rebase", "--", branch])
    }

    pub(crate) fn revert(&self, commit: &str) -> Result<String, GitError> {
        let commit = self.revision(commit)?;
        self.operation(&["revert", "--no-edit", "--", commit])
    }

    pub(crate) fn stash_drop(&self, reference: &str) -> Result<String, GitError> {
        let reference = self.revision(reference)?;
        self.operation(&["stash", "drop", "--", reference])
    }

    pub(crate) fn stash_pop(&self, reference: &str) -> Result<String, GitError> {
        let reference = self.revision(reference)?;
        self.operation(&["stash", "pop", "--", reference])
    }

    pub(crate) fn stash_push(&self) -> Result<String, GitError> {
        self.operation(&["stash", "push", "--include-untracked"])
    }
}
