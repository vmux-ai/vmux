use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::command::{CommandOutput, CommandText, SpoolAppend};
use crate::core::worktree::BaseRef;
#[cfg(test)]
use crate::event::DiffLine;
use crate::platform::SeparatedDiffSpool;

use super::branch_highlight::BranchCheckout;
use super::branch_spool::{BranchDiffCommandSpec, BranchDiffText};
#[cfg(test)]
use super::review_diff::DiffSource;
#[cfg(test)]
use super::review_window::ReviewDiffWindow;
use super::{BranchIsCurrent, GitError, Repository};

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
                Vec::from(BranchCheckout(root))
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
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        let base = BaseRef::try_from((root, reference))
            .map_err(|()| GitError("no base branch found".to_string()))?;
        let (merge_base, stderr, ok) = CommandText::from(CommandOutput::try_from((
            root,
            ["merge-base", reference, base.as_ref()].as_slice(),
        ))?)
        .0;
        if !ok {
            return Err(GitError::from((merge_base.as_str(), stderr.as_str())));
        }
        Ok(Self {
            #[cfg(feature = "ui")]
            reference: String::from(&base),
            merge_base: merge_base.trim().to_string(),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct BranchDiff<'a>(pub(super) &'a Path);

#[cfg(test)]
impl BranchDiff<'_> {
    pub(super) fn lines_for_paths(
        self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<Vec<DiffLine>, GitError> {
        let source = DiffSource::try_from((self.0, reference, None, paths))?;
        ReviewDiffWindow::try_from((&source, &Repository(self.0.to_path_buf()), 0, u32::MAX))
            .map(|window| window.lines)
    }
}

impl TryFrom<(BranchDiff<'_>, &str, u32, &Path)> for BranchDiffText {
    type Error = GitError;

    fn try_from(
        (diff, reference, context, prefix): (BranchDiff<'_>, &str, u32, &Path),
    ) -> Result<Self, Self::Error> {
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        if let Ok(checkout) = Repository::try_from((BranchCheckout(diff.0), reference)) {
            return Self::try_from((BranchDiff(&checkout.0), reference, context, prefix));
        }
        let branch = BranchDiffContext::try_from((diff.0, reference))?;
        Self::try_from(BranchDiffCommandSpec {
            root: diff.0,
            branch: &branch,
            context,
            prefix,
            targets: &[],
        })
    }
}

impl<'a> TryFrom<(&'a Path, &str, u32, &Path, &mut File)> for BranchDiff<'a> {
    type Error = GitError;

    fn try_from(
        (root, reference, context, prefix, output): (&'a Path, &str, u32, &Path, &mut File),
    ) -> Result<Self, Self::Error> {
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        if let Ok(checkout) = Repository::try_from((BranchCheckout(root), reference)) {
            let _ =
                BranchDiff::try_from((checkout.0.as_path(), reference, context, prefix, output))?;
            return Ok(Self(root));
        }
        let branch = BranchDiffContext::try_from((root, reference))?;
        SeparatedDiffSpool::try_from(&mut *output)?;
        let command = Command::from(BranchDiffCommandSpec {
            root,
            branch: &branch,
            context,
            prefix,
            targets: &[],
        });
        let _ = SpoolAppend::try_from((&command, &mut *output))?;
        for (path, repository, reference) in &branch.submodules {
            let _ = BranchDiff::try_from((
                repository.0.as_path(),
                reference.as_str(),
                context,
                prefix.join(path).as_path(),
                &mut *output,
            ))?;
        }
        Ok(Self(root))
    }
}
