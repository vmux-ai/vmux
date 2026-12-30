use std::path::{Component, Path, PathBuf};

use crate::core::command::GitCommand;
use crate::core::worktree::{BranchHolder, CheckoutInfo, SubmoduleCheckouts};
use crate::platform::RegularFileBytes;

use super::review_diff::DiffFileContent;
use super::{GitError, Repository};

#[derive(Clone, Copy)]
pub(super) struct BranchCheckout<'a>(pub(super) &'a Path);

impl From<BranchCheckout<'_>> for bool {
    fn from(checkout: BranchCheckout<'_>) -> Self {
        !checkout.0.as_os_str().is_empty()
            && checkout
                .0
                .components()
                .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
    }
}

impl TryFrom<(BranchCheckout<'_>, &Path)> for DiffFileContent {
    type Error = GitError;

    fn try_from((checkout, path): (BranchCheckout<'_>, &Path)) -> Result<Self, Self::Error> {
        if !bool::from(BranchCheckout(path)) {
            return Err(GitError("invalid branch diff path".to_string()));
        }
        let root = checkout
            .0
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve repository: {error}")))?;
        let absolute = checkout.0.join(path);
        let parent = absolute
            .parent()
            .ok_or_else(|| GitError("invalid branch diff path".to_string()))?
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve file parent: {error}")))?;
        if !parent.starts_with(&root) {
            return Err(GitError("branch diff path escapes repository".to_string()));
        }
        match RegularFileBytes::try_from((absolute.as_path(), GitCommand::MAX_DIFF_FILE_BYTES))?.0 {
            Ok(bytes) => Ok(Self::from(String::from_utf8_lossy(&bytes).into_owned())),
            Err(size) => Ok(Self::from(size)),
        }
    }
}

impl From<BranchCheckout<'_>> for Vec<(PathBuf, Repository, String)> {
    fn from(checkout: BranchCheckout<'_>) -> Self {
        SubmoduleCheckouts::from(checkout.0)
            .0
            .into_iter()
            .map(|submodule| {
                (
                    submodule.relative,
                    Repository::at(submodule.root),
                    submodule.branch,
                )
            })
            .collect()
    }
}

impl TryFrom<(BranchCheckout<'_>, &str)> for Repository {
    type Error = ();

    fn try_from((checkout, reference): (BranchCheckout<'_>, &str)) -> Result<Self, Self::Error> {
        let info = CheckoutInfo::try_from(checkout.0).map_err(|_| ())?;
        let root = checkout.0.canonicalize().map_err(|_| ())?;
        let holder = Vec::<BranchHolder>::try_from(&info)
            .map_err(|_| ())?
            .into_iter()
            .find(|holder| holder.branch == reference)
            .ok_or(())?;
        let path = holder.checkout.ok_or(())?.canonicalize().map_err(|_| ())?;
        if path != root {
            Ok(Self::at(path))
        } else {
            Err(())
        }
    }
}
