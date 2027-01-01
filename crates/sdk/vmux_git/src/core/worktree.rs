use std::fs::File;
use std::path::{Path, PathBuf};

use crate::core::repository::{CommandOutput, CommandText, GitError};
use crate::platform::{OpenedWorktreeLock, WorktreeFileUnlocked};

#[cfg(test)]
pub(crate) use branches::SubmoduleCheckout;
pub(crate) use branches::SubmoduleCheckouts;
pub use branches::{BaseRef, BranchChange, BranchHolder};
pub use checkout_query::{
    LinkedCheckout, LinkedWorkspaceError, ValidatedLinkedWorkspace, WorktreeCommand, WorktreeInfo,
    WorktreeRegistration,
};
use info::MainWorktreeRoot;
pub use info::{InitCheckout, InitialSnapshot, RepoInfo, RepoLabel, RepoName};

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
                if CommandText::try_from((
                    input_dir.as_path(),
                    ["rev-parse", "--is-bare-repository"].as_slice(),
                ))
                .ok()
                .is_some_and(|CommandText((stdout, _, ok))| ok && stdout.trim() == "true") =>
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

impl TryFrom<&Path> for WorktreeFileLockGuard {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let path = CheckoutInfo::try_from(root)?
            .common_dir
            .join("vmux-worktrees.lock");
        Ok(Self(OpenedWorktreeLock::try_from(path.as_path())?.0))
    }
}

#[cfg(test)]
impl WorktreeFileLockGuard {
    fn acquire(root: &Path) -> Result<Self, GitError> {
        Self::try_from(root)
    }
}

struct RolledBackWorktree;

impl TryFrom<(&CheckoutInfo, &Path, &str, bool)> for RolledBackWorktree {
    type Error = GitError;

    fn try_from(
        (checkout, path, branch, delete_branch): (&CheckoutInfo, &Path, &str, bool),
    ) -> Result<Self, Self::Error> {
        let path = if path.is_dir() {
            path.canonicalize()
                .map_err(|error| GitError(format!("invalid worktree path: {error}")))?
        } else {
            let parent = path
                .parent()
                .ok_or_else(|| GitError("worktree path has no parent".to_string()))?
                .canonicalize()
                .map_err(|error| GitError(format!("invalid worktree parent: {error}")))?;
            let name = path
                .file_name()
                .ok_or_else(|| GitError("worktree path has no file name".to_string()))?;
            parent.join(name)
        };
        let registration = Vec::<WorktreeRegistration>::try_from(checkout)?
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
        let current = String::try_from(&CheckoutInfo::try_from(path.as_path())?)?;
        if current != branch {
            return Err(GitError(format!(
                "worktree no longer owns branch {branch}: {}",
                path.display()
            )));
        }
        let (stdout, stderr, clean) = CommandText::try_from((
            path.as_path(),
            [
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored=matching",
            ]
            .as_slice(),
        ))?
        .0;
        if !clean {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        if !stdout.trim().is_empty() {
            return Err(GitError(format!(
                "worktree contains local files and was not removed: {}",
                path.display()
            )));
        }
        let path = path.to_string_lossy();
        let args = ["worktree", "remove", "--", path.as_ref()];
        let (stdout, stderr, removed) =
            CommandText::try_from((checkout.root.as_path(), args.as_slice()))?.0;
        if !removed {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        if delete_branch {
            let (stdout, stderr, deleted) = CommandText::try_from((
                checkout.root.as_path(),
                ["branch", "-D", "--", branch].as_slice(),
            ))?
            .0;
            if !deleted {
                return Err(GitError::from((stdout.as_str(), stderr.as_str())));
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
        let (stdout, stderr, ok) = CommandText::try_from((
            checkout.root.as_path(),
            ["config", "--local", "--", &key, base].as_slice(),
        ))?
        .0;
        if ok {
            return Ok(Self);
        }
        let error = GitError::from((stdout.as_str(), stderr.as_str()));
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

pub(super) struct RevParsePath(pub(super) PathBuf);

impl TryFrom<(&Path, &str, &str)> for RevParsePath {
    type Error = GitError;

    fn try_from((dir, flag, label): (&Path, &str, &str)) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = CommandText::try_from((
            dir,
            ["rev-parse", "--path-format=absolute", flag].as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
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

impl TryFrom<(&CheckoutInfo, &Path, &str, &str)> for WorktreeInfo {
    type Error = GitError;

    fn try_from(
        (checkout, path, branch, base): (&CheckoutInfo, &Path, &str, &str),
    ) -> Result<Self, Self::Error> {
        let _lock = WorktreeFileLockGuard::try_from(checkout.root.as_path())?;
        if branch.is_empty() || branch.starts_with('-') || base.is_empty() || base.starts_with('-')
        {
            return Err(GitError("invalid worktree branch or base ref".into()));
        }
        let path_str = path.to_string_lossy();
        let (stdout, stderr, ok) = CommandText::try_from((
            checkout.root.as_path(),
            [
                "worktree",
                "add",
                "-b",
                branch,
                "--",
                path_str.as_ref(),
                base,
            ]
            .as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        let _ = RecordedBranchBase::try_from((checkout, path, branch, base, true))?;
        Ok(Self {
            path: path.to_path_buf(),
            branch: branch.to_string(),
            base_ref: base.to_string(),
            repo_root: checkout.root.clone(),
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
        let _lock = WorktreeFileLockGuard::try_from(self.root.as_path())?;
        if path.symlink_metadata().is_ok() {
            return Err(GitError(format!(
                "worktree recovery path already exists: {}",
                path.display()
            )));
        }
        let normalized_path = if path.is_dir() {
            path.canonicalize()
                .map_err(|error| GitError(format!("invalid worktree path: {error}")))?
        } else {
            let parent = path
                .parent()
                .ok_or_else(|| GitError("worktree path has no parent".to_string()))?
                .canonicalize()
                .map_err(|error| GitError(format!("invalid worktree parent: {error}")))?;
            let name = path
                .file_name()
                .ok_or_else(|| GitError("worktree path has no file name".to_string()))?;
            parent.join(name)
        };
        let registrations = Vec::<WorktreeRegistration>::try_from(self)?;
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
            let (stdout, stderr, ok) = CommandText::try_from((
                self.root.as_path(),
                ["worktree", "remove", "--force", "--", path_str.as_ref()].as_slice(),
            ))?
            .0;
            if !ok {
                return Err(GitError::from((stdout.as_str(), stderr.as_str())));
            }
            if let Some(registration) =
                Vec::<WorktreeRegistration>::try_from(self)?
                    .iter()
                    .find(|registration| {
                        registration.branch.as_deref() == Some(branch)
                            && registration.path != normalized_path
                    })
            {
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
        let (stdout, stderr, ok) = CommandText::try_from((
            self.root.as_path(),
            ["worktree", "add", "--", path_str.as_ref(), branch].as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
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
        let _lock = WorktreeFileLockGuard::try_from(self.root.as_path())?;
        let path_str = path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push("--");
        args.push(path_str.as_ref());
        let (stdout, stderr, ok) = CommandText::try_from((self.root.as_path(), args.as_slice()))?.0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        if !branch.is_empty() && !branch.starts_with('-') {
            let _ = CommandText::try_from((
                self.root.as_path(),
                ["branch", "-D", "--", branch].as_slice(),
            ));
        }
        Ok(())
    }

    pub fn discard_worktree(
        &self,
        path: &Path,
        branch: &str,
        delete_branch: bool,
    ) -> Result<(), GitError> {
        let _lock = WorktreeFileLockGuard::try_from(self.root.as_path())?;
        let _ = RolledBackWorktree::try_from((self, path, branch, delete_branch))?;
        Ok(())
    }

    pub fn exclude_path(&self) -> Option<PathBuf> {
        let (stdout, _, ok) = CommandText::try_from((
            self.root.as_path(),
            [
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "info/exclude",
            ]
            .as_slice(),
        ))
        .ok()?
        .0;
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
        let (dirs, _, ok) = CommandText::from(
            CommandOutput::try_from((
                dir,
                [
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-dir",
                    "--git-common-dir",
                ]
                .as_slice(),
            ))
            .map_err(|_| ())?,
        )
        .0;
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
        Ok(Self(PathBuf::from(MainWorktreeRoot {
            checkout: &checkout.root,
            common: &common_dir,
        })))
    }
}

#[cfg(test)]
mod tests;
