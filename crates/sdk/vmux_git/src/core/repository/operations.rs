use std::path::Path;

use crate::core::command::GitCommand;
use crate::core::parse;
#[cfg(any(feature = "ui", test))]
use crate::core::worktree::CheckoutInfo;

use super::diff_spool::DiffText;
use super::{GitError, GitRepositoryCmd};

#[derive(Clone, Copy)]
pub struct WorkingTreeOperations<'a>(pub &'a Path);

impl<'a> TryFrom<(&'a Path, &Path, u32, bool)> for WorkingTreeOperations<'a> {
    type Error = GitError;

    fn try_from(
        (root, file, index, accept): (&'a Path, &Path, u32, bool),
    ) -> Result<Self, Self::Error> {
        let target = GitRepositoryCmd(root).relative_path(file);
        let diff = DiffText::try_from((root, target.as_path(), false, 0))?.0;
        if diff.trim().is_empty() {
            return Err(GitError("no unstaged changes for this file".into()));
        }
        let (header, hunks) = parse::HunkPatches::from(diff.as_str()).into();
        let body = hunks
            .get(index as usize)
            .ok_or_else(|| GitError("hunk index out of range".into()))?;
        GitRepositoryCmd(root).apply_patch(&format!("{header}{body}"), !accept)?;
        Ok(Self(root))
    }
}

impl<'a> TryFrom<(&'a Path, &Path)> for WorkingTreeOperations<'a> {
    type Error = GitError;

    fn try_from((root, file): (&'a Path, &Path)) -> Result<Self, Self::Error> {
        match GitRepositoryCmd(root).file_operation(file, &["restore", "--staged", "--"]) {
            Ok(()) => Ok(Self(root)),
            Err(error) => {
                let (_, _, has_head) = GitCommand::read(root, &["rev-parse", "--verify", "HEAD"])?;
                if has_head {
                    return Err(error);
                }
                GitRepositoryCmd(root).file_operation(file, &["rm", "--cached", "--"])?;
                Ok(Self(root))
            }
        }
    }
}

impl<'a> TryFrom<(&'a Path, &[&str], &Path)> for WorkingTreeOperations<'a> {
    type Error = GitError;

    fn try_from((root, verb, file): (&'a Path, &[&str], &Path)) -> Result<Self, Self::Error> {
        GitRepositoryCmd(root).file_operation(file, verb)?;
        Ok(Self(root))
    }
}

impl<'a> TryFrom<(&'a Path, &[&str])> for WorkingTreeOperations<'a> {
    type Error = GitError;

    fn try_from((root, args): (&'a Path, &[&str])) -> Result<Self, Self::Error> {
        GitRepositoryCmd(root).run(args)?;
        Ok(Self(root))
    }
}

#[cfg(any(feature = "ui", test))]
pub(crate) struct GitOperationOutput(pub(crate) String);

#[cfg(any(feature = "ui", test))]
impl TryFrom<(&Path, &[&str])> for GitOperationOutput {
    type Error = GitError;

    fn try_from((root, args): (&Path, &[&str])) -> Result<Self, Self::Error> {
        GitRepositoryCmd(root).operation(args).map(Self)
    }
}

#[cfg(any(feature = "ui", test))]
impl TryFrom<(&Path, &[&str], &str)> for GitOperationOutput {
    type Error = GitError;

    fn try_from((root, args, rev): (&Path, &[&str], &str)) -> Result<Self, Self::Error> {
        let rev = GitRepositoryCmd(root).revision(rev)?;
        let mut full = Vec::with_capacity(args.len() + 1);
        full.extend_from_slice(args);
        full.push(rev);
        GitRepositoryCmd(root).operation(&full).map(Self)
    }
}

#[cfg(any(feature = "ui", test))]
pub(crate) struct CreatedBranch(pub(crate) String);

#[cfg(any(feature = "ui", test))]
impl TryFrom<(&Path, &str, &str)> for CreatedBranch {
    type Error = GitError;

    fn try_from((root, branch, start_point): (&Path, &str, &str)) -> Result<Self, Self::Error> {
        let checkout = CheckoutInfo::try_from(root)?;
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
        let start_point = GitRepositoryCmd(root).revision(start_point)?;
        GitRepositoryCmd(root)
            .operation(&["branch", "--", branch, start_point])
            .map(Self)
    }
}

#[cfg(test)]
impl WorkingTreeOperations<'_> {
    pub fn apply_hunk(self, file: &Path, index: u32, accept: bool) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, file, index, accept)).map(drop)
    }

    pub fn stage(self, file: &Path) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, ["add", "--"].as_slice(), file)).map(drop)
    }

    pub fn unstage(self, file: &Path) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, file)).map(drop)
    }

    pub fn discard(self, file: &Path) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, ["restore", "--"].as_slice(), file)).map(drop)
    }

    pub fn commit(self, message: &str) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, ["commit", "-m", message].as_slice())).map(drop)
    }

    pub fn push(self) -> Result<(), GitError> {
        WorkingTreeOperations::try_from((self.0, ["push"].as_slice())).map(drop)
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct GitRepositoryActions<'a>(pub(crate) &'a Path);

#[cfg(test)]
impl GitRepositoryActions<'_> {
    pub(crate) fn cherry_pick(&self, commit: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["cherry-pick", "--"].as_slice(), commit))
            .map(|output| output.0)
    }

    pub(crate) fn create_branch(
        &self,
        branch: &str,
        start_point: &str,
    ) -> Result<String, GitError> {
        CreatedBranch::try_from((self.0, branch, start_point)).map(|created| created.0)
    }

    pub(crate) fn delete_branch(&self, branch: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["branch", "-d", "--", branch].as_slice()))
            .map(|output| output.0)
    }

    pub(crate) fn fast_forward(&self, branch: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["merge", "--ff-only", "--"].as_slice(), branch))
            .map(|output| output.0)
    }

    pub(crate) fn merge(&self, branch: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["merge", "--no-edit", "--"].as_slice(), branch))
            .map(|output| output.0)
    }

    pub(crate) fn rebase(&self, branch: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["rebase", "--"].as_slice(), branch))
            .map(|output| output.0)
    }

    pub(crate) fn revert(&self, commit: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["revert", "--no-edit", "--"].as_slice(), commit))
            .map(|output| output.0)
    }

    pub(crate) fn stash_drop(&self, reference: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["stash", "drop", "--"].as_slice(), reference))
            .map(|output| output.0)
    }

    pub(crate) fn stash_pop(&self, reference: &str) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["stash", "pop", "--"].as_slice(), reference))
            .map(|output| output.0)
    }

    pub(crate) fn stash_push(&self) -> Result<String, GitError> {
        GitOperationOutput::try_from((self.0, ["stash", "push", "--include-untracked"].as_slice()))
            .map(|output| output.0)
    }
}
