use std::path::{Path, PathBuf};

use crate::core::worktree::{CheckoutInfo, SubmoduleCheckout};
use crate::driver::{GitCommand, GitFsIo};

use super::review_diff::DiffFileContent;
use super::{GitError, GitRepository, GitRepositoryOps};

impl GitRepositoryOps<'_> {
    pub(super) fn read_diff_file(&self, path: &Path) -> Result<DiffFileContent, GitError> {
        if !Self::safe_relative_path(path) {
            return Err(GitError("invalid branch diff path".to_string()));
        }
        let root = self
            .0
            .0
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve repository: {error}")))?;
        let absolute = self.0.0.join(path);
        let parent = absolute
            .parent()
            .ok_or_else(|| GitError("invalid branch diff path".to_string()))?
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve file parent: {error}")))?;
        if !parent.starts_with(&root) {
            return Err(GitError("branch diff path escapes repository".to_string()));
        }
        match GitFsIo::read_regular_file(&absolute, GitCommand::MAX_DIFF_FILE_BYTES)? {
            Ok(bytes) => Ok(DiffFileContent::from_text(
                String::from_utf8_lossy(&bytes).into_owned(),
            )),
            Err(size) => Ok(DiffFileContent::too_large(size)),
        }
    }

    pub(super) fn safe_relative_path(path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && path.components().all(|component| {
                matches!(
                    component,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            })
    }

    pub(super) fn branch_submodules(&self) -> Vec<(PathBuf, GitRepository, String)> {
        SubmoduleCheckout::list(&self.0.0)
            .into_iter()
            .map(|submodule| {
                (
                    submodule.relative().to_path_buf(),
                    GitRepository::at(submodule.root()),
                    submodule.branch().to_string(),
                )
            })
            .collect()
    }

    pub(super) fn branch_checkout(&self, reference: &str) -> Option<GitRepository> {
        let checkout = CheckoutInfo::try_from(self.0.0.as_path()).ok()?;
        let root = self.0.0.canonicalize().ok()?;
        let holder = checkout
            .branch_holders()
            .ok()?
            .into_iter()
            .find(|holder| holder.branch == reference)?;
        let path = holder.checkout?.canonicalize().ok()?;
        (path != root).then(|| GitRepository::at(path))
    }
}
