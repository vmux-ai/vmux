use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::repository::{CommandOutput, CommandText, GitError};
use crate::platform::{CommonDirPath, GitDirPath, HeadBranchName};

use super::CheckoutInfo;
use super::branches::BranchHolder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitCheckout<'a>(pub &'a Path);

impl TryFrom<InitCheckout<'_>> for CheckoutInfo {
    type Error = GitError;

    fn try_from(InitCheckout(dir): InitCheckout<'_>) -> Result<Self, Self::Error> {
        let dir = dir
            .canonicalize()
            .map_err(|error| GitError(format!("invalid workspace directory: {error}")))?;
        if !dir.is_dir() {
            return Err(GitError("workspace path is not a directory".to_string()));
        }
        let (stdout, stderr, ok) =
            CommandText::try_from((dir.as_path(), ["init", "--quiet"].as_slice()))?.0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        Self::try_from(dir.as_path())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InitialSnapshot<'a>(pub &'a CheckoutInfo, pub &'a str);

impl TryFrom<InitialSnapshot<'_>> for () {
    type Error = GitError;

    fn try_from(
        InitialSnapshot(checkout, message): InitialSnapshot<'_>,
    ) -> Result<Self, Self::Error> {
        let (_, _, has_head) = CommandText::try_from((
            checkout.root.as_path(),
            ["rev-parse", "--verify", "HEAD"].as_slice(),
        ))?
        .0;
        if has_head {
            return Ok(());
        }
        let (stdout, stderr, added) =
            CommandText::try_from((checkout.root.as_path(), ["add", "--all"].as_slice()))?.0;
        if !added {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        let (stdout, stderr, committed) = CommandText::try_from((
            checkout.root.as_path(),
            [
                "-c",
                "user.name=vmux",
                "-c",
                "user.email=knowledge@vmux.ai",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "--message",
                message,
            ]
            .as_slice(),
        ))?
        .0;
        if !committed {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        Ok(())
    }
}

impl TryFrom<&CheckoutInfo> for String {
    type Error = GitError;

    fn try_from(checkout: &CheckoutInfo) -> Result<Self, Self::Error> {
        if let Ok(CommandText((stdout, _, true))) = CommandText::try_from((
            checkout.root.as_path(),
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
        )) {
            let name = stdout.trim();
            if !name.is_empty() {
                return Ok(name.to_string());
            }
        }
        let (stdout, stderr, ok) = CommandText::try_from((
            checkout.root.as_path(),
            ["rev-parse", "--short", "HEAD"].as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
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

impl<'a> From<&'a RepoInfo> for &'a Path {
    fn from(info: &'a RepoInfo) -> Self {
        if !info.main_worktree_root.as_os_str().is_empty() {
            return &info.main_worktree_root;
        }
        if info
            .common_dir
            .file_name()
            .is_some_and(|name| name == ".git")
        {
            return info.common_dir.parent().unwrap_or(&info.repo_root);
        }
        &info.repo_root
    }
}

impl From<&RepoInfo> for String {
    fn from(info: &RepoInfo) -> Self {
        let named = <&Path>::from(info)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty());
        named.unwrap_or_else(|| info.name.clone())
    }
}

pub struct RepoName(pub String);

impl From<&Path> for RepoName {
    fn from(dir: &Path) -> Self {
        if let Ok(output) =
            CommandOutput::try_from((dir, ["remote", "get-url", "origin"].as_slice()))
            && let (remote, _, true) = CommandText::from(output).0
            && let Some(name) = remote
                .trim()
                .trim_end_matches('/')
                .rsplit(['/', ':'])
                .next()
                .map(|segment| segment.trim_end_matches(".git"))
                .filter(|name| !name.is_empty())
        {
            return Self(name.to_string());
        }
        Self(
            dir.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| dir.to_string_lossy().into_owned()),
        )
    }
}

#[cfg(test)]
impl RepoInfo {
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

impl TryFrom<&Path> for RepoLabel {
    type Error = ();

    fn try_from(dir: &Path) -> Result<Self, Self::Error> {
        let git_dir = GitDirPath::from(dir).0.ok_or(())?;
        let common = CommonDirPath::from(git_dir.as_path()).0;
        let project = common
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            project,
            branch: HeadBranchName::from(git_dir.as_path())
                .0
                .unwrap_or_default(),
        })
    }
}

pub(super) struct MainWorktreeRoot<'a> {
    pub(super) checkout: &'a Path,
    pub(super) common: &'a Path,
}

impl From<MainWorktreeRoot<'_>> for PathBuf {
    fn from(root: MainWorktreeRoot<'_>) -> Self {
        if root.common.file_name().is_some_and(|name| name == ".git") {
            return root.common.parent().unwrap_or(root.checkout).to_path_buf();
        }
        let common = root.common.to_string_lossy();
        if let Ok(output) = CommandOutput::try_from((
            root.checkout,
            [
                "--git-dir",
                &common,
                "config",
                "--path",
                "--get",
                "core.worktree",
            ]
            .as_slice(),
        )) && let (configured, _, true) = CommandText::from(output).0
        {
            let configured = configured.strip_suffix('\n').unwrap_or(&configured);
            if !configured.is_empty() {
                let path = Self::from(configured);
                let resolved = if path.is_absolute() {
                    path
                } else {
                    root.common.join(path)
                };
                if let Ok(resolved) = resolved.canonicalize() {
                    return resolved;
                }
            }
        }
        root.checkout.to_path_buf()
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

        assert_eq!(HeadBranchName::from(git_dir.as_path()).0, None);
        assert_eq!(CommonDirPath::from(git_dir.as_path()).0, git_dir);

        let real_head = dir.path().join("real-head");
        fs::write(&real_head, "ref: refs/heads/main\n").unwrap();
        fs::remove_file(&fifo_head).unwrap();
        symlink(&real_head, &fifo_head).unwrap();
        assert_eq!(HeadBranchName::from(git_dir.as_path()).0, None);
    }
}
