use std::path::{Path, PathBuf};

use crate::core::command::GitCommand;
use crate::core::worktree::BaseRef;
use crate::event::{DiffLine, GitBranchFileEntry};

use super::{GitError, GitRepository, GitRepositoryCmd, GitRepositoryOps};

pub(super) struct BranchDiffContext {
    pub(super) merge_base: String,
    pub(super) selected: Option<String>,
    pub(super) submodules: Vec<(PathBuf, GitRepository, String)>,
}

pub(super) struct BranchBase {
    pub(super) reference: String,
    pub(super) merge_base: String,
}

impl GitRepositoryOps<'_> {
    pub fn branch_diff_lines(&self, reference: &str) -> Result<Vec<DiffLine>, GitError> {
        let stdout = self.branch_diff_text(reference, 3, Path::new(""))?;
        Ok(super::review_diff::DiffSource::highlight_diff(
            &self.0.0, &stdout,
        ))
    }

    #[cfg(test)]
    pub(super) fn branch_diff_lines_for_paths(
        &self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<Vec<DiffLine>, GitError> {
        let source = self.branch_diff_source_for_paths(reference, paths)?;
        source.window(self.0, 0, u32::MAX).map(|(_, lines)| lines)
    }

    pub(super) fn branch_files(
        &self,
        reference: &str,
        prefix: &Path,
    ) -> Result<Vec<GitBranchFileEntry>, GitError> {
        let repository = self
            .branch_checkout(reference)
            .unwrap_or_else(|| self.0.clone());
        let ops = GitRepositoryOps(&repository);
        let base = ops.branch_base(reference)?;
        ops.branch_files_against(reference, prefix, &base.merge_base)
    }

    pub(super) fn branch_base(&self, reference: &str) -> Result<BranchBase, GitError> {
        let reference = GitRepositoryCmd(&self.0.0).revision(reference)?;
        let base = BaseRef::resolve_for(&self.0.0, reference)
            .ok_or_else(|| GitError("no base branch found".to_string()))?;
        let (merge_base, stderr, ok) =
            GitCommand::read(&self.0.0, &["merge-base", reference, base.as_str()])?;
        if !ok {
            return Err(GitCommand::error(&merge_base, &stderr));
        }
        Ok(BranchBase {
            reference: base.branch().to_string(),
            merge_base: merge_base.trim().to_string(),
        })
    }

    pub(super) fn branch_diff_text(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
    ) -> Result<String, GitError> {
        let reference = GitRepositoryCmd(&self.0.0).revision(reference)?;
        if let Some(checkout) = self.branch_checkout(reference) {
            return GitRepositoryOps(&checkout).branch_diff_text(reference, context, prefix);
        }
        let branch = self.branch_diff_context(reference)?;
        self.branch_diff_text_with(&branch, context, prefix, &[])
    }

    pub(super) fn branch_diff_spool_at(
        &self,
        reference: &str,
        context: u32,
        prefix: &Path,
        output: &mut std::fs::File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(&self.0.0).revision(reference)?;
        if let Some(checkout) = self.branch_checkout(reference) {
            return GitRepositoryOps(&checkout)
                .branch_diff_spool_at(reference, context, prefix, output);
        }
        let branch = self.branch_diff_context(reference)?;
        Self::separate_diff_spool(output)?;
        let mut command = self.branch_diff_command(&branch, context, prefix, &[]);
        GitCommand::spool_into(&mut command, output)?;
        for (path, repository, reference) in &branch.submodules {
            GitRepositoryOps(repository).branch_diff_spool_at(
                reference,
                context,
                &prefix.join(path),
                output,
            )?;
        }
        Ok(())
    }

    fn branch_diff_context(&self, reference: &str) -> Result<BranchDiffContext, GitError> {
        let base = self.branch_base(reference)?;
        Ok(self.branch_diff_context_against(reference, base.merge_base))
    }

    pub(super) fn branch_diff_context_against(
        &self,
        reference: &str,
        merge_base: String,
    ) -> BranchDiffContext {
        let current = GitRepositoryCmd(&self.0.0).branch_is_current(reference);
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
