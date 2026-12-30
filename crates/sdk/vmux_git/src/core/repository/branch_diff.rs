use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::command::GitCommand;
use crate::core::worktree::BaseRef;
#[cfg(test)]
use crate::event::DiffLine;
use crate::platform::SeparatedDiffSpool;

use super::branch_highlight::BranchCheckout;
use super::branch_spool::{BranchDiffCommandSpec, BranchDiffText};
#[cfg(test)]
use super::review_diff::DiffSource;
use super::{BranchIsCurrent, GitError, GitRepositoryCmd, Repository};

pub(super) struct BranchDiffContext {
    pub(super) merge_base: String,
    pub(super) selected: Option<String>,
    pub(super) submodules: Vec<(PathBuf, Repository, String)>,
}

impl From<(&Path, &str, String)> for BranchDiffContext {
    fn from((root, reference, merge_base): (&Path, &str, String)) -> Self {
        let current = BranchIsCurrent::from((root, reference)).0;
        Self {
            merge_base,
            selected: (!current).then(|| reference.to_string()),
            submodules: if current {
                BranchCheckout(root).submodules()
            } else {
                Vec::new()
            },
        }
    }
}

impl TryFrom<(&Path, &str)> for BranchDiffContext {
    type Error = GitError;

    fn try_from((root, reference): (&Path, &str)) -> Result<Self, Self::Error> {
        let base = BranchBase::try_from((root, reference))?;
        Ok(Self::from((root, reference, base.merge_base)))
    }
}

pub(super) struct BranchBase {
    #[cfg(feature = "ui")]
    pub(super) reference: String,
    pub(super) merge_base: String,
}

impl TryFrom<(&Path, &str)> for BranchBase {
    type Error = GitError;

    fn try_from((root, reference): (&Path, &str)) -> Result<Self, Self::Error> {
        let reference = GitRepositoryCmd(root).revision(reference)?;
        let base = BaseRef::resolve_for(root, reference)
            .ok_or_else(|| GitError("no base branch found".to_string()))?;
        let (merge_base, stderr, ok) =
            GitCommand::read(root, &["merge-base", reference, base.as_str()])?;
        if !ok {
            return Err(GitCommand::error(&merge_base, &stderr));
        }
        Ok(Self {
            #[cfg(feature = "ui")]
            reference: base.branch().to_string(),
            merge_base: merge_base.trim().to_string(),
        })
    }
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
        let source = DiffSource::try_from((self.0, reference, None, paths))?;
        source
            .window(&Repository::at(self.0), 0, u32::MAX)
            .map(|(_, lines)| lines)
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
        let branch = BranchDiffContext::try_from((self.0, reference))?;
        BranchDiffText::try_from(BranchDiffCommandSpec {
            root: self.0,
            branch: &branch,
            context,
            prefix,
            targets: &[],
        })
        .map(|text| text.0)
    }

    pub(super) fn spool_at(
        self,
        reference: &str,
        context: u32,
        prefix: &Path,
        output: &mut File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        if let Some(checkout) = BranchCheckout(self.0).worktree_for(reference) {
            return BranchDiff(&checkout.0).spool_at(reference, context, prefix, output);
        }
        let branch = BranchDiffContext::try_from((self.0, reference))?;
        SeparatedDiffSpool::try_from(&mut *output)?;
        let mut command = Command::from(BranchDiffCommandSpec {
            root: self.0,
            branch: &branch,
            context,
            prefix,
            targets: &[],
        });
        GitCommand::spool_into(&mut command, output)?;
        for (path, repository, reference) in &branch.submodules {
            BranchDiff(&repository.0).spool_at(reference, context, &prefix.join(path), output)?;
        }
        Ok(())
    }
}
