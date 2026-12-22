use std::path::{Path, PathBuf};

use crate::core::command::GitCommand;
use crate::core::worktree::BaseRef;
#[cfg(test)]
use crate::event::DiffLine;
use crate::event::GitBranchFileEntry;

use super::branch_files::BranchFilesOps;
use super::branch_highlight::BranchHighlightOps;
use super::branch_paths::BranchPathsOps;
use super::branch_spool::BranchSpoolOps;
use super::{GitError, GitRepository, GitRepositoryCmd};

pub(super) struct BranchDiffContext {
    pub(super) merge_base: String,
    pub(super) selected: Option<String>,
    pub(super) submodules: Vec<(PathBuf, GitRepository, String)>,
}

pub(super) struct BranchBase {
    pub(super) reference: String,
    pub(super) merge_base: String,
}

pub(super) trait BranchDiffOps {
    #[cfg(test)]
    fn branch_diff_lines_for_paths(
        &self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<Vec<DiffLine>, GitError>;

    fn branch_files(
        &self,
        reference: &str,
        prefix: &Path,
    ) -> Result<Vec<GitBranchFileEntry>, GitError>;

    fn branch_base(&self, reference: &str) -> Result<BranchBase, GitError>;

    fn branch_diff_text(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
    ) -> Result<String, GitError>;

    fn branch_diff_spool_at(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
        output: &mut std::fs::File,
    ) -> Result<(), GitError>;

    fn branch_diff_context(&self, reference: &str) -> Result<BranchDiffContext, GitError>;

    fn branch_diff_context_against(&self, reference: &str, merge_base: String)
    -> BranchDiffContext;
}

impl BranchDiffOps for GitRepository {
    #[cfg(test)]
    fn branch_diff_lines_for_paths(
        &self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<Vec<DiffLine>, GitError> {
        let source = self.branch_diff_source_for_paths(reference, paths)?;
        source.window(self, 0, u32::MAX).map(|(_, lines)| lines)
    }

    fn branch_files(
        &self,
        reference: &str,
        prefix: &Path,
    ) -> Result<Vec<GitBranchFileEntry>, GitError> {
        let repository = self
            .branch_checkout(reference)
            .unwrap_or_else(|| self.clone());
        let base = repository.branch_base(reference)?;
        repository.branch_files_against(reference, prefix, &base.merge_base)
    }

    fn branch_base(&self, reference: &str) -> Result<BranchBase, GitError> {
        let reference = GitRepositoryCmd(&self.0).revision(reference)?;
        let base = BaseRef::resolve_for(&self.0, reference)
            .ok_or_else(|| GitError("no base branch found".to_string()))?;
        let (merge_base, stderr, ok) =
            GitCommand::read(&self.0, &["merge-base", reference, base.as_str()])?;
        if !ok {
            return Err(GitCommand::error(&merge_base, &stderr));
        }
        Ok(BranchBase {
            reference: base.branch().to_string(),
            merge_base: merge_base.trim().to_string(),
        })
    }

    fn branch_diff_text(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
    ) -> Result<String, GitError> {
        let reference = GitRepositoryCmd(&self.0).revision(reference)?;
        if let Some(checkout) = self.branch_checkout(reference) {
            return checkout.branch_diff_text(reference, context, prefix);
        }
        let branch = self.branch_diff_context(reference)?;
        self.branch_diff_text_with(&branch, context, prefix, &[])
    }

    fn branch_diff_spool_at(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
        output: &mut std::fs::File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(&self.0).revision(reference)?;
        if let Some(checkout) = self.branch_checkout(reference) {
            return checkout.branch_diff_spool_at(reference, context, prefix, output);
        }
        let branch = self.branch_diff_context(reference)?;
        Self::separate_diff_spool(output)?;
        let mut command = self.branch_diff_command(&branch, context, prefix, &[]);
        GitCommand::spool_into(&mut command, output)?;
        for (path, repository, reference) in &branch.submodules {
            repository.branch_diff_spool_at(reference, context, &prefix.join(path), output)?;
        }
        Ok(())
    }

    fn branch_diff_context(&self, reference: &str) -> Result<BranchDiffContext, GitError> {
        let base = self.branch_base(reference)?;
        Ok(self.branch_diff_context_against(reference, base.merge_base))
    }

    fn branch_diff_context_against(
        &self,
        reference: &str,
        merge_base: String,
    ) -> BranchDiffContext {
        let current = GitRepositoryCmd(&self.0).branch_is_current(reference);
        BranchDiffContext {
            merge_base,
            selected: (!current).then(|| reference.to_string()),
            submodules: if current {
                self.branch_submodules()
            } else {
                Vec::new()
            },
        }
    }
}
