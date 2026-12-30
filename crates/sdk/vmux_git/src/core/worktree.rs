use std::fs::File;
use std::path::{Path, PathBuf};

use crate::core::repository::{GitCommand, GitError};
use crate::platform::{OpenedWorktreeLock, WorktreeFileUnlocked};

#[cfg(test)]
pub(crate) use branches::SubmoduleCheckout;
pub(crate) use branches::SubmoduleCheckouts;
pub use branches::{BaseRef, BranchChange, BranchHolder};
pub use checkout_query::{
    LinkedWorkspaceError, ValidatedLinkedWorkspace, WorktreeCommand, WorktreeInfo,
    WorktreeRegistration,
};
use info::MainWorktreeRoot;
pub use info::{RepoInfo, RepoLabel};

mod branches;
mod checkout_query;
mod info;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutInfo {
    pub root: PathBuf,
    pub common_dir: PathBuf,
}

struct BareCheckoutRoot(PathBuf);

impl From<(&Path, &Path)> for BareCheckoutRoot {
    fn from((input_dir, common_dir): (&Path, &Path)) -> Self {
        Self(
            common_dir
                .file_name()
                .filter(|name| *name == ".git")
                .and_then(|_| common_dir.parent())
                .filter(|root| input_dir != common_dir && input_dir.starts_with(root))
                .unwrap_or(common_dir)
                .to_path_buf(),
        )
    }
}

impl TryFrom<&Path> for CheckoutInfo {
    type Error = GitError;

    fn try_from(dir: &Path) -> Result<Self, Self::Error> {
        let input_dir = dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid checkout directory: {error}")))?;
        if !input_dir.is_dir() {
            return Err(GitError("checkout path is not a directory".to_string()));
        }
        let common_dir =
            RevParsePath::try_from((input_dir.as_path(), "--git-common-dir", "git common dir"))?.0;
        let common_dir = common_dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid git common directory: {error}")))?;
        let root = match RevParsePath::try_from((
            input_dir.as_path(),
            "--show-toplevel",
            "git checkout root",
        )) {
            Ok(root) => root.0,
            Err(_)
                if GitCommand::run(&input_dir, &["rev-parse", "--is-bare-repository"])
                    .ok()
                    .is_some_and(|(stdout, _, ok)| ok && stdout.trim() == "true") =>
            {
                BareCheckoutRoot::from((input_dir.as_path(), common_dir.as_path())).0
            }
            Err(error) => return Err(error),
        };
        let root = root
            .canonicalize()
            .map_err(|error| GitError(format!("invalid checkout root: {error}")))?;
        if !root.is_dir() || !input_dir.starts_with(&root) {
            return Err(GitError(
                "git checkout root does not contain the input directory".to_string(),
            ));
        }
        Ok(Self { root, common_dir })
    }
}

struct WorktreeFileLockGuard(File);

impl Drop for WorktreeFileLockGuard {
    fn drop(&mut self) {
        let _ = WorktreeFileUnlocked::from(&self.0);
    }
}

struct RepositoryWorktreeLock {
    _guard: WorktreeFileLockGuard,
}

impl TryFrom<&Path> for RepositoryWorktreeLock {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let path = CheckoutInfo::try_from(root)?
            .common_dir
            .join("vmux-worktrees.lock");
        Ok(Self {
            _guard: WorktreeFileLockGuard(OpenedWorktreeLock::try_from(path.as_path())?.0),
        })
    }
}

#[cfg(test)]
impl RepositoryWorktreeLock {
    fn acquire(root: &Path) -> Result<Self, GitError> {
        Self::try_from(root)
    }
}

struct ValidatedDiscard(PathBuf);

impl TryFrom<(&CheckoutInfo, &Path, &str)> for ValidatedDiscard {
    type Error = GitError;

    fn try_from(
        (checkout, path, branch): (&CheckoutInfo, &Path, &str),
    ) -> Result<Self, Self::Error> {
        let path = NormalizedWorktreePath::try_from(path)?.0;
        let registration = checkout
            .worktree_registrations()?
            .into_iter()
            .find(|registration| registration.path == path)
            .ok_or_else(|| {
                GitError(format!(
                    "worktree is no longer registered: {}",
                    path.display()
                ))
            })?;
        if registration.branch.as_deref() != Some(branch) {
            return Err(GitError(format!(
                "worktree branch changed before cleanup: {}",
                path.display()
            )));
        }
        let current = CheckoutInfo::try_from(path.as_path())?.head_ref()?;
        if current != branch {
            return Err(GitError(format!(
                "worktree no longer owns branch {branch}: {}",
                path.display()
            )));
        }
        let (stdout, stderr, clean) = GitCommand::run(
            &path,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored=matching",
            ],
        )?;
        if !clean {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        if !stdout.trim().is_empty() {
            return Err(GitError(format!(
                "worktree contains local files and was not removed: {}",
                path.display()
            )));
        }
        Ok(Self(path))
    }
}

struct RolledBackWorktree;

impl TryFrom<(&CheckoutInfo, &Path, &str, bool)> for RolledBackWorktree {
    type Error = GitError;

    fn try_from(
        (checkout, path, branch, delete_branch): (&CheckoutInfo, &Path, &str, bool),
    ) -> Result<Self, Self::Error> {
        let path = ValidatedDiscard::try_from((checkout, path, branch))?.0;
        let path = path.to_string_lossy();
        let args = ["worktree", "remove", "--", path.as_ref()];
        let (stdout, stderr, removed) = GitCommand::run(&checkout.root, &args)?;
        if !removed {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        if delete_branch {
            let (stdout, stderr, deleted) =
                GitCommand::run(&checkout.root, &["branch", "-D", "--", branch])?;
            if !deleted {
                return Err(GitCommand::error(&stdout, &stderr));
            }
        }
        Ok(Self)
    }
}

struct RecordedBranchBase;

impl TryFrom<(&CheckoutInfo, &Path, &str, &str, bool)> for RecordedBranchBase {
    type Error = GitError;

    fn try_from(
        (checkout, path, branch, base, delete_branch): (&CheckoutInfo, &Path, &str, &str, bool),
    ) -> Result<Self, Self::Error> {
        let key = format!("branch.{branch}.vmux-base");
        let (stdout, stderr, ok) =
            GitCommand::run(&checkout.root, &["config", "--local", "--", &key, base])?;
        if ok {
            return Ok(Self);
        }
        let error = GitCommand::error(&stdout, &stderr);
        if let Err(rollback) = RolledBackWorktree::try_from((checkout, path, branch, delete_branch))
        {
            return Err(GitError(format!(
                "{}; failed to roll back worktree: {}",
                error.0, rollback.0
            )));
        }
        Err(error)
    }
}

pub(super) struct NormalizedWorktreePath(pub(super) PathBuf);

impl TryFrom<&Path> for NormalizedWorktreePath {
    type Error = GitError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        if path.is_dir() {
            return path
                .canonicalize()
                .map(Self)
                .map_err(|error| GitError(format!("invalid worktree path: {error}")));
        }
        let parent = path
            .parent()
            .ok_or_else(|| GitError("worktree path has no parent".to_string()))?
            .canonicalize()
            .map_err(|error| GitError(format!("invalid worktree parent: {error}")))?;
        let name = path
            .file_name()
            .ok_or_else(|| GitError("worktree path has no file name".to_string()))?;
        Ok(Self(parent.join(name)))
    }
}

pub(super) struct RevParsePath(pub(super) PathBuf);

impl TryFrom<(&Path, &str, &str)> for RevParsePath {
    type Error = GitError;

    fn try_from((dir, flag, label): (&Path, &str, &str)) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) =
            GitCommand::run(dir, &["rev-parse", "--path-format=absolute", flag])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let value = stdout
            .strip_suffix("\r\n")
            .or_else(|| stdout.strip_suffix('\n'))
            .unwrap_or(&stdout);
        if value.is_empty() {
            return Err(GitError(format!("{label} is empty")));
        }
        Ok(Self(PathBuf::from(value)))
    }
}

impl CheckoutInfo {
    pub fn add_worktree(
        &self,
        path: &Path,
        branch: &str,
        base: &str,
    ) -> Result<WorktreeInfo, GitError> {
        let _lock = RepositoryWorktreeLock::try_from(self.root.as_path())?;
        if branch.is_empty() || branch.starts_with('-') || base.is_empty() || base.starts_with('-')
        {
            return Err(GitError("invalid worktree branch or base ref".into()));
        }
        let path_str = path.to_string_lossy();
        let (stdout, stderr, ok) = GitCommand::run(
            &self.root,
            &[
                "worktree",
                "add",
                "-b",
                branch,
                "--",
                path_str.as_ref(),
                base,
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let _ = RecordedBranchBase::try_from((self, path, branch, base, true))?;
        Ok(WorktreeInfo {
            path: path.to_path_buf(),
            branch: branch.to_string(),
            base_ref: base.to_string(),
            repo_root: self.root.clone(),
        })
    }
}

#[cfg(test)]
impl CheckoutInfo {
    pub fn add_existing_worktree(
        &self,
        path: &Path,
        branch: &str,
        base_ref: &str,
    ) -> Result<WorktreeInfo, GitError> {
        let _lock = RepositoryWorktreeLock::try_from(self.root.as_path())?;
        if path.symlink_metadata().is_ok() {
            return Err(GitError(format!(
                "worktree recovery path already exists: {}",
                path.display()
            )));
        }
        let normalized_path = NormalizedWorktreePath::try_from(path)?.0;
        let registrations = self.worktree_registrations()?;
        let target_registration = registrations
            .iter()
            .find(|registration| registration.path == normalized_path);
        if let Some(registration) = target_registration
            && registration.branch.as_deref() != Some(branch)
        {
            return Err(GitError(format!(
                "worktree path is registered to a different branch: {}",
                normalized_path.display()
            )));
        }
        if let Some(registration) = registrations.iter().find(|registration| {
            registration.branch.as_deref() == Some(branch) && registration.path != normalized_path
        }) {
            return Err(GitError(format!(
                "branch {branch} is registered to another worktree: {}",
                registration.path.display()
            )));
        }
        if target_registration.is_some() {
            let path_str = normalized_path.to_string_lossy();
            let (stdout, stderr, ok) = GitCommand::run(
                &self.root,
                &["worktree", "remove", "--force", "--", path_str.as_ref()],
            )?;
            if !ok {
                return Err(GitCommand::error(&stdout, &stderr));
            }
            if let Some(registration) = self.worktree_registrations()?.iter().find(|registration| {
                registration.branch.as_deref() == Some(branch)
                    && registration.path != normalized_path
            }) {
                return Err(GitError(format!(
                    "branch {branch} is registered to another worktree: {}",
                    registration.path.display()
                )));
            }
        }
        if branch.is_empty() || branch.starts_with('-') || base_ref.starts_with('-') {
            return Err(GitError("invalid worktree branch or base ref".into()));
        }
        let path_str = normalized_path.to_string_lossy();
        let (stdout, stderr, ok) = GitCommand::run(
            &self.root,
            &["worktree", "add", "--", path_str.as_ref(), branch],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let _ = RecordedBranchBase::try_from((
            self,
            normalized_path.as_path(),
            branch,
            base_ref,
            false,
        ))?;
        Ok(WorktreeInfo {
            path: normalized_path,
            branch: branch.to_string(),
            base_ref: base_ref.to_string(),
            repo_root: self.root.clone(),
        })
    }

    pub fn remove_worktree(&self, path: &Path, branch: &str, force: bool) -> Result<(), GitError> {
        let _lock = RepositoryWorktreeLock::try_from(self.root.as_path())?;
        let path_str = path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push("--");
        args.push(path_str.as_ref());
        let (stdout, stderr, ok) = GitCommand::run(&self.root, &args)?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        if !branch.is_empty() && !branch.starts_with('-') {
            let _ = GitCommand::run(&self.root, &["branch", "-D", "--", branch]);
        }
        Ok(())
    }

    pub fn discard_worktree(
        &self,
        path: &Path,
        branch: &str,
        delete_branch: bool,
    ) -> Result<(), GitError> {
        let _lock = RepositoryWorktreeLock::try_from(self.root.as_path())?;
        let _ = RolledBackWorktree::try_from((self, path, branch, delete_branch))?;
        Ok(())
    }

    pub fn exclude_path(&self) -> Option<PathBuf> {
        let (stdout, _, ok) = GitCommand::run(
            &self.root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "info/exclude",
            ],
        )
        .ok()?;
        if !ok {
            return None;
        }
        let path = stdout.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    fn bare_checkout_root(input_dir: &Path, common_dir: &Path) -> PathBuf {
        BareCheckoutRoot::from((input_dir, common_dir)).0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRepoRoot(pub PathBuf);

impl TryFrom<&Path> for LinkedRepoRoot {
    type Error = ();

    fn try_from(dir: &Path) -> Result<Self, Self::Error> {
        let (dirs, _, ok) = GitCommand::read(
            dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ],
        )
        .map_err(|_| ())?;
        if !ok {
            return Err(());
        }
        let mut dirs = dirs.lines().map(PathBuf::from);
        let git_dir = dirs.next().ok_or(())?;
        let common_dir = dirs.next().ok_or(())?;
        if git_dir == common_dir {
            return Err(());
        }
        let checkout = CheckoutInfo::try_from(dir).map_err(|_| ())?;
        Ok(Self(
            MainWorktreeRoot {
                checkout: &checkout.root,
                common: &common_dir,
            }
            .resolve(),
        ))
    }
}

#[cfg(test)]
mod tests;
