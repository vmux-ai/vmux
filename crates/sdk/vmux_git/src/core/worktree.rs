use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use crate::core::repository::{GitCommand, GitError};
use crate::platform::{GitPlatform, Host};

pub(crate) use branches::SubmoduleCheckout;
pub use branches::{BaseRef, BranchChange, BranchHolder};
pub use checkout_query::{
    ValidatedLinkedWorkspace, WorktreeCommand, WorktreeInfo, WorktreeRegistration,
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

impl TryFrom<&Path> for CheckoutInfo {
    type Error = GitError;

    fn try_from(dir: &Path) -> Result<Self, Self::Error> {
        let input_dir = dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid checkout directory: {error}")))?;
        if !input_dir.is_dir() {
            return Err(GitError("checkout path is not a directory".to_string()));
        }
        let common_dir = Self::rev_parse_path(&input_dir, "--git-common-dir", "git common dir")?;
        let common_dir = common_dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid git common directory: {error}")))?;
        let root = match Self::rev_parse_path(&input_dir, "--show-toplevel", "git checkout root") {
            Ok(root) => root,
            Err(_) if Self::is_bare_repository(&input_dir) => {
                Self::bare_checkout_root(&input_dir, &common_dir)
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

struct RepositoryWorktreeLock(File);

impl Drop for RepositoryWorktreeLock {
    fn drop(&mut self) {
        Host::unlock_worktree_file(&self.0);
    }
}

impl RepositoryWorktreeLock {
    fn acquire(root: &Path) -> Result<Self, GitError> {
        let path = CheckoutInfo::try_from(root)?
            .common_dir
            .join("vmux-worktrees.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|error| GitError(format!("failed to open worktree lock: {error}")))?;
        Host::lock_worktree_file(&file)?;
        Ok(Self(file))
    }
}

struct WorktreeArgs<'a>(&'a Path);

impl WorktreeArgs<'_> {
    fn validate_refs(branch: &str, base: &str) -> Result<(), GitError> {
        if branch.is_empty() || branch.starts_with('-') || base.is_empty() || base.starts_with('-')
        {
            return Err(GitError("invalid worktree branch or base ref".into()));
        }
        Ok(())
    }

    fn add_new(&self, path: &Path, branch: &str, base: &str) -> Result<(), GitError> {
        Self::validate_refs(branch, base)?;
        let path_str = path.to_string_lossy();
        let (stdout, stderr, ok) = GitCommand::run(
            self.0,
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
        Ok(())
    }

    fn remove(&self, path: &Path, branch: &str, force: bool) -> Result<(), GitError> {
        let path_str = path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push("--");
        args.push(path_str.as_ref());
        let (stdout, stderr, ok) = GitCommand::run(self.0, &args)?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        if !branch.is_empty() && !branch.starts_with('-') {
            let _ = GitCommand::run(self.0, &["branch", "-D", "--", branch]);
        }
        Ok(())
    }
}

impl CheckoutInfo {
    fn normalize_worktree_path(path: &Path) -> Result<PathBuf, GitError> {
        if path.is_dir() {
            return path
                .canonicalize()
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
        Ok(parent.join(name))
    }

    fn rev_parse_path(dir: &Path, flag: &str, label: &str) -> Result<PathBuf, GitError> {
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
        Ok(PathBuf::from(value))
    }

    fn is_bare_repository(dir: &Path) -> bool {
        GitCommand::run(dir, &["rev-parse", "--is-bare-repository"])
            .ok()
            .is_some_and(|(stdout, _, ok)| ok && stdout.trim() == "true")
    }

    fn bare_checkout_root(input_dir: &Path, common_dir: &Path) -> PathBuf {
        common_dir
            .file_name()
            .filter(|name| *name == ".git")
            .and_then(|_| common_dir.parent())
            .filter(|root| input_dir != common_dir && input_dir.starts_with(root))
            .unwrap_or(common_dir)
            .to_path_buf()
    }

    pub fn add_worktree(
        &self,
        path: &Path,
        branch: &str,
        base: &str,
    ) -> Result<WorktreeInfo, GitError> {
        let _lock = RepositoryWorktreeLock::acquire(&self.root)?;
        WorktreeArgs(&self.root).add_new(path, branch, base)?;
        self.record_base_or_rollback(path, branch, base, true)?;
        Ok(WorktreeInfo {
            path: path.to_path_buf(),
            branch: branch.to_string(),
            base_ref: base.to_string(),
            repo_root: self.root.clone(),
        })
    }

    pub fn add_existing_worktree(
        &self,
        path: &Path,
        branch: &str,
        base_ref: &str,
    ) -> Result<WorktreeInfo, GitError> {
        let _lock = RepositoryWorktreeLock::acquire(&self.root)?;
        if path.symlink_metadata().is_ok() {
            return Err(GitError(format!(
                "worktree recovery path already exists: {}",
                path.display()
            )));
        }
        let normalized_path = Self::normalize_worktree_path(path)?;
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
        self.record_base_or_rollback(&normalized_path, branch, base_ref, false)?;
        Ok(WorktreeInfo {
            path: normalized_path,
            branch: branch.to_string(),
            base_ref: base_ref.to_string(),
            repo_root: self.root.clone(),
        })
    }

    pub fn remove_worktree(&self, path: &Path, branch: &str, force: bool) -> Result<(), GitError> {
        let _lock = RepositoryWorktreeLock::acquire(&self.root)?;
        WorktreeArgs(&self.root).remove(path, branch, force)
    }

    fn record_base(&self, branch: &str, base: &str) -> Result<(), GitError> {
        let key = format!("branch.{branch}.vmux-base");
        let (stdout, stderr, ok) =
            GitCommand::run(&self.root, &["config", "--local", "--", &key, base])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Ok(())
    }

    fn record_base_or_rollback(
        &self,
        path: &Path,
        branch: &str,
        base: &str,
        delete_branch: bool,
    ) -> Result<(), GitError> {
        let Err(error) = self.record_base(branch, base) else {
            return Ok(());
        };
        if let Err(rollback) = vmux_job::blocking::BlockingCancellation::without(|| {
            self.rollback_worktree(path, branch, delete_branch)
        }) {
            return Err(GitError(format!(
                "{}; failed to roll back worktree: {}",
                error.0, rollback.0
            )));
        }
        Err(error)
    }

    fn rollback_worktree(
        &self,
        path: &Path,
        branch: &str,
        delete_branch: bool,
    ) -> Result<(), GitError> {
        let path = self.validate_discard(path, branch)?;
        let path = path.to_string_lossy();
        let args = ["worktree", "remove", "--", path.as_ref()];
        let (stdout, stderr, removed) = GitCommand::run(&self.root, &args)?;
        if !removed {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        if delete_branch {
            let (stdout, stderr, deleted) =
                GitCommand::run(&self.root, &["branch", "-D", "--", branch])?;
            if !deleted {
                return Err(GitCommand::error(&stdout, &stderr));
            }
        }
        Ok(())
    }

    fn validate_discard(&self, path: &Path, branch: &str) -> Result<PathBuf, GitError> {
        let path = Self::normalize_worktree_path(path)?;
        let registration = self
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
        Ok(path)
    }

    pub fn discard_worktree(
        &self,
        path: &Path,
        branch: &str,
        delete_branch: bool,
    ) -> Result<(), GitError> {
        let _lock = RepositoryWorktreeLock::acquire(&self.root)?;
        vmux_job::blocking::BlockingCancellation::without(|| {
            self.rollback_worktree(path, branch, delete_branch)
        })
    }

    pub fn prune_worktrees(&self) -> Result<(), GitError> {
        let _lock = RepositoryWorktreeLock::acquire(&self.root)?;
        let (stdout, stderr, ok) =
            GitCommand::run(&self.root, &["worktree", "prune", "--expire", "now"])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Ok(())
    }

    pub fn validate_branch_name(&self, branch: &str) -> Result<(), GitError> {
        if branch.is_empty() || branch.trim() != branch {
            return Err(GitError(
                "branch name is empty or has surrounding whitespace".to_string(),
            ));
        }
        let (stdout, stderr, ok) =
            GitCommand::run(&self.root, &["check-ref-format", "--branch", branch])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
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
}

pub struct LinkedRepoRoot;

impl LinkedRepoRoot {
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let (dirs, _, ok) = GitCommand::read(
            dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ],
        )
        .ok()?;
        if !ok {
            return None;
        }
        let mut dirs = dirs.lines().map(PathBuf::from);
        let git_dir = dirs.next()?;
        let common_dir = dirs.next()?;
        if git_dir == common_dir {
            return None;
        }
        let checkout = CheckoutInfo::try_from(dir).ok()?;
        Some(
            MainWorktreeRoot {
                checkout: &checkout.root,
                common: &common_dir,
            }
            .resolve(),
        )
    }
}

#[cfg(test)]
mod tests;
