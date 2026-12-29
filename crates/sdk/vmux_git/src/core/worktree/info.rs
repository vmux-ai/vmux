use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::repository::{GitCommand, GitError};
use crate::platform::{CommonDirPath, GitDirPath, HeadBranchName};

use super::CheckoutInfo;
use super::branches::BranchHolder;

impl CheckoutInfo {
    pub fn initialize(dir: &Path) -> Result<Self, GitError> {
        let dir = dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid workspace directory: {error}")))?;
        if !dir.is_dir() {
            return Err(GitError("workspace path is not a directory".to_string()));
        }
        let (stdout, stderr, ok) = GitCommand::run(&dir, &["init", "--quiet"])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Self::try_from(dir.as_path())
    }

    pub fn ensure_initial_commit(&self) -> Result<(), GitError> {
        let (_, _, has_head) = GitCommand::run(&self.root, &["rev-parse", "--verify", "HEAD"])?;
        if has_head {
            return Ok(());
        }
        let (stdout, stderr, ok) = GitCommand::run(
            &self.root,
            &[
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "--message",
                "Initial commit",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Ok(())
    }

    pub fn ensure_initial_snapshot(&self, message: &str) -> Result<(), GitError> {
        let (_, _, has_head) = GitCommand::run(&self.root, &["rev-parse", "--verify", "HEAD"])?;
        if has_head {
            return Ok(());
        }
        let (stdout, stderr, added) = GitCommand::run(&self.root, &["add", "--all"])?;
        if !added {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let (stdout, stderr, committed) = GitCommand::run(
            &self.root,
            &[
                "-c",
                "user.name=vmux",
                "-c",
                "user.email=knowledge@vmux.ai",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "--message",
                message,
            ],
        )?;
        if !committed {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Ok(())
    }

    pub fn head_ref(&self) -> Result<String, GitError> {
        if let Ok((stdout, _, true)) =
            GitCommand::run(&self.root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        {
            let name = stdout.trim();
            if !name.is_empty() {
                return Ok(name.to_string());
            }
        }
        let (stdout, stderr, ok) = GitCommand::run(&self.root, &["rev-parse", "--short", "HEAD"])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        Ok(stdout.trim().to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepoInfo {
    pub name: String,
    pub branch: String,
    #[serde(skip)]
    pub branches: Arc<[BranchHolder]>,
    pub base_ref: String,
    pub is_worktree: bool,
    pub uncommitted: u32,
    pub ahead: u32,
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
    pub repo_root: PathBuf,
    pub(super) main_worktree_root: PathBuf,
    pub(crate) git_dir: PathBuf,
    pub(crate) common_dir: PathBuf,
    pub(crate) worktrees_dir: Option<PathBuf>,
    pub(crate) identity: PathBuf,
}

impl RepoInfo {
    pub fn main_worktree_root(&self) -> &Path {
        if !self.main_worktree_root.as_os_str().is_empty() {
            return &self.main_worktree_root;
        }
        if self
            .common_dir
            .file_name()
            .is_some_and(|name| name == ".git")
        {
            return self.common_dir.parent().unwrap_or(&self.repo_root);
        }
        &self.repo_root
    }

    pub fn main_worktree_name(&self) -> String {
        let named = self
            .main_worktree_root()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty());
        named.unwrap_or_else(|| self.name.clone())
    }

    pub fn name_at(dir: &Path) -> String {
        if let Ok((remote, _, true)) = GitCommand::read(dir, &["remote", "get-url", "origin"])
            && let Some(name) = Self::name_from_remote(&remote)
        {
            return name;
        }
        dir.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned())
    }

    pub(super) fn name_from_remote(url: &str) -> Option<String> {
        let name = url
            .trim()
            .trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()?
            .trim_end_matches(".git");
        (!name.is_empty()).then(|| name.to_string())
    }
}

pub struct RepoLabel {
    pub project: String,
    pub branch: String,
}

impl RepoLabel {
    pub fn read(dir: &Path) -> Option<Self> {
        let git_dir = Self::git_dir_of(dir)?;
        let common = Self::common_dir_of(&git_dir);
        let project = common
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(Self {
            project,
            branch: Self::branch_in(&git_dir).unwrap_or_default(),
        })
    }

    fn git_dir_of(dir: &Path) -> Option<PathBuf> {
        GitDirPath::from(dir).0
    }

    fn common_dir_of(git_dir: &Path) -> PathBuf {
        CommonDirPath::from(git_dir).0
    }

    fn branch_in(git_dir: &Path) -> Option<String> {
        HeadBranchName::from(git_dir).0
    }
}

pub(super) struct MainWorktreeRoot<'a> {
    pub(super) checkout: &'a Path,
    pub(super) common: &'a Path,
}

impl MainWorktreeRoot<'_> {
    pub(super) fn resolve(&self) -> PathBuf {
        if self.common.file_name().is_some_and(|name| name == ".git") {
            return self.common.parent().unwrap_or(self.checkout).to_path_buf();
        }
        let common = self.common.to_string_lossy();
        if let Ok((configured, _, true)) = GitCommand::read(
            self.checkout,
            &[
                "--git-dir",
                &common,
                "config",
                "--path",
                "--get",
                "core.worktree",
            ],
        ) {
            let configured = configured.strip_suffix('\n').unwrap_or(&configured);
            if !configured.is_empty() {
                let path = PathBuf::from(configured);
                let root = if path.is_absolute() {
                    path
                } else {
                    self.common.join(path)
                };
                if let Ok(root) = root.canonicalize() {
                    return root;
                }
            }
        }
        self.checkout.to_path_buf()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn common_dir_and_branch_ignore_fifos_and_symlinks_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path().join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        let fifo_head = git_dir.join("HEAD");
        let c_head = CString::new(fifo_head.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_head.as_ptr(), 0o600) }, 0);
        let fifo_common = git_dir.join("commondir");
        let c_common = CString::new(fifo_common.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_common.as_ptr(), 0o600) }, 0);

        assert_eq!(RepoLabel::branch_in(&git_dir), None);
        assert_eq!(RepoLabel::common_dir_of(&git_dir), git_dir);

        let real_head = dir.path().join("real-head");
        fs::write(&real_head, "ref: refs/heads/main\n").unwrap();
        fs::remove_file(&fifo_head).unwrap();
        symlink(&real_head, &fifo_head).unwrap();
        assert_eq!(RepoLabel::branch_in(&git_dir), None);
    }
}
