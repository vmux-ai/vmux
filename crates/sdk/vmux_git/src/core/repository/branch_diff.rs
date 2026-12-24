use std::path::{Path, PathBuf};

use crate::core::command::GitCommand;
use crate::core::worktree::BaseRef;
#[cfg(test)]
use crate::event::DiffLine;
#[cfg(any(feature = "ui", test))]
use crate::event::GitBranchFileEntry;

#[cfg(any(feature = "ui", test))]
use super::branch_files::BranchFiles;
use super::branch_highlight::BranchCheckout;
use super::branch_paths::BranchPaths;
use super::branch_spool::BranchSpool;
use super::{GitError, GitRepository, GitRepositoryCmd};

pub(super) struct BranchDiffContext {
    pub(super) merge_base: String,
    pub(super) selected: Option<String>,
    pub(super) submodules: Vec<(PathBuf, GitRepository, String)>,
}

pub(super) struct BranchBase {
    #[cfg(feature = "ui")]
    pub(super) reference: String,
    pub(super) merge_base: String,
}

#[derive(Clone, Copy)]
pub(super) struct BranchDiff<'a>(pub(super) &'a Path);

impl BranchDiff<'_> {
    #[cfg(test)]
    pub(super) fn lines_for_paths(
        self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<Vec<DiffLine>, GitError> {
        let source = BranchPaths(self.0).diff_source(reference, paths)?;
        source
            .window(&GitRepository::at(self.0), 0, u32::MAX)
            .map(|(_, lines)| lines)
    }

    #[cfg(any(feature = "ui", test))]
    pub(super) fn files(
        self,
        reference: &str,
        prefix: &Path,
    ) -> Result<Vec<GitBranchFileEntry>, GitError> {
        let repository = BranchCheckout(self.0)
            .worktree_for(reference)
            .unwrap_or_else(|| GitRepository::at(self.0));
        let base = BranchDiff(&repository.0).base(reference)?;
        BranchFiles(&repository.0).entries_against(reference, prefix, &base.merge_base)
    }

    pub(super) fn base(self, reference: &str) -> Result<BranchBase, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let base = BaseRef::resolve_for(self.0, reference)
            .ok_or_else(|| GitError("no base branch found".to_string()))?;
        let (merge_base, stderr, ok) =
            GitCommand::read(self.0, &["merge-base", reference, base.as_str()])?;
        if !ok {
            return Err(GitCommand::error(&merge_base, &stderr));
        }
        Ok(BranchBase {
            #[cfg(feature = "ui")]
            reference: base.branch().to_string(),
            merge_base: merge_base.trim().to_string(),
        })
    }

    pub(super) fn text(
        self,
        reference: &str,
        context: u32,
        prefix: &Path,
    ) -> Result<String, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        if let Some(checkout) = BranchCheckout(self.0).worktree_for(reference) {
            return BranchDiff(&checkout.0).text(reference, context, prefix);
        }
        let branch = self.context(reference)?;
        BranchSpool(self.0).diff_text_with(&branch, context, prefix, &[])
    }

    pub(super) fn spool_at(
        self,
        reference: &str,
        context: u32,
        prefix: &Path,
        output: &mut std::fs::File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        if let Some(checkout) = BranchCheckout(self.0).worktree_for(reference) {
            return BranchDiff(&checkout.0).spool_at(reference, context, prefix, output);
        }
        let branch = self.context(reference)?;
        BranchPaths::separate_spool(output)?;
        let mut command = BranchSpool(self.0).diff_command(&branch, context, prefix, &[]);
        GitCommand::spool_into(&mut command, output)?;
        for (path, repository, reference) in &branch.submodules {
            BranchDiff(&repository.0).spool_at(reference, context, &prefix.join(path), output)?;
        }
        Ok(())
    }

    pub(super) fn context(self, reference: &str) -> Result<BranchDiffContext, GitError> {
        let base = self.base(reference)?;
        Ok(self.context_against(reference, base.merge_base))
    }

    pub(super) fn context_against(self, reference: &str, merge_base: String) -> BranchDiffContext {
        let current = GitRepositoryCmd(self.0).branch_is_current(reference);
        BranchDiffContext {
            merge_base,
            selected: (!current).then(|| reference.to_string()),
            submodules: if current {
                BranchCheckout(self.0).submodules()
            } else {
                Vec::new()
            },
        }
    }
}
