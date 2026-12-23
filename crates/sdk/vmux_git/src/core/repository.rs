use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;

pub(crate) use crate::core::command::GitCommand;
use crate::core::parse;
use crate::core::worktree::CheckoutInfo;
use crate::event::{FileGitBranch, FileStatus, GitBranchFileEntry, GitFileStatus, GitPathChange};
use crate::platform::{GitPlatform, Host};

#[cfg(any(feature = "ui", test))]
pub(crate) use branch_files::BranchFilesOps;
#[cfg(feature = "ui")]
pub(crate) use branch_paths::BranchPathsOps;
pub(crate) use catalog::GitCatalogPage;
#[cfg(feature = "ui")]
pub(crate) use catalog::{BranchFilesCatalog, GitCatalogSnapshot, RepositorySummary};
pub use operations::RepositoryOperations;
#[cfg(feature = "ui")]
pub(crate) use review_diff::DiffSource;
#[cfg(feature = "ui")]
pub(crate) use review_index::ContentDiffOps;
pub use review_window::RepositoryDiffExt;
#[cfg(any(feature = "ui", test))]
pub(crate) use review_window::ReviewWindowOps;
pub use snapshot::RepositorySnapshotExt;
#[cfg(feature = "ui")]
pub(crate) use snapshot::RepositorySummaryLoader;
#[cfg(feature = "ui")]
pub(crate) use snapshot::RequestPath;

mod branch_diff;
mod branch_files;
pub(crate) mod branch_highlight;
mod branch_paths;
mod branch_spool;
mod branch_untracked;
mod catalog;
mod diff_spool;
pub(crate) mod operations;
mod review_diff;
mod review_index;
mod review_window;
mod snapshot;

#[derive(Debug, Clone)]
pub struct GitError(pub String);

#[derive(Clone, Component, Debug)]
pub struct GitRepository(PathBuf);

impl GitRepository {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn discover(file: &Path) -> Result<Self, GitError> {
        Self::discover_with_worktree(file).map(|(repository, _)| repository)
    }
}

pub trait RepositoryExt: Sized {
    fn discover_with_worktree(file: &Path) -> Result<(Self, bool), GitError>;

    fn path(&self) -> &Path;

    fn has_repository(file: &Path) -> bool;

    fn non_repository_status(path: &Path) -> GitFileStatus;

    fn status(&self, file: &Path) -> Result<GitFileStatus, GitError>;

    fn file_branches(&self) -> Result<Vec<FileGitBranch>, GitError>;

    fn file_statuses(&self) -> Result<HashMap<String, FileStatus>, GitError>;

    fn dirty_paths(&self) -> Result<HashSet<String>, GitError>;
}

impl RepositoryExt for GitRepository {
    fn discover_with_worktree(file: &Path) -> Result<(Self, bool), GitError> {
        let (stdout, stderr, ok) = GitCommand::run(
            &StartDir(file).path(),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-dir",
                "--git-common-dir",
            ],
        )?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        let mut paths = stdout.lines().map(PathBuf::from);
        let Some(repo_root) = paths.next() else {
            return Err(GitError("missing repository root".into()));
        };
        let Some(git_dir) = paths.next() else {
            return Err(GitError("missing git directory".into()));
        };
        let Some(common_dir) = paths.next() else {
            return Err(GitError("missing common git directory".into()));
        };
        Ok((Self(repo_root), git_dir != common_dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn has_repository(file: &Path) -> bool {
        StartDir(file).has_repository()
    }

    fn non_repository_status(path: &Path) -> GitFileStatus {
        GitFileStatus {
            path: path.to_string_lossy().into_owned(),
            branch: String::new(),
            ahead: 0,
            behind: 0,
            has_upstream: false,
            file_status: FileStatus::Clean,
            staged_count: 0,
            repo_root: String::new(),
        }
    }

    fn status(&self, file: &Path) -> Result<GitFileStatus, GitError> {
        GitCatalogPage::statuses(&self.0, &[file.to_path_buf()])?
            .pop()
            .ok_or_else(|| GitError("missing git status result".into()))
    }

    fn file_branches(&self) -> Result<Vec<FileGitBranch>, GitError> {
        Ok(CheckoutInfo::try_from(self.path())?
            .branch_holders()?
            .into_iter()
            .map(|branch| {
                let checkout = branch.checkout_path();
                FileGitBranch {
                    name: branch.branch,
                    checkout,
                }
            })
            .collect())
    }

    fn file_statuses(&self) -> Result<HashMap<String, FileStatus>, GitError> {
        let args = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ];
        let (stdout, stderr, ok) = GitCommand::read_bytes(&self.0, &args)?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        Ok(parse::ParsedStatuses::parse(&stdout).into())
    }

    fn dirty_paths(&self) -> Result<HashSet<String>, GitError> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            &self.0,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        )?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        Ok(parse::ParsedStatuses::changed_paths(&stdout))
    }
}

#[derive(Clone, Copy)]
struct GitRepositoryCmd<'a>(&'a Path);

impl GitRepositoryCmd<'_> {
    fn run(self, args: &[&str]) -> Result<String, GitError> {
        let (stdout, stderr, ok) =
            GitCommand::run_with_timeout(self.0, args, GitCommand::OPERATION_TIMEOUT)?;
        if ok {
            Ok(stdout)
        } else {
            Err(GitCommand::error(&stdout, &stderr))
        }
    }

    fn revision(self, value: &str) -> Result<&str, GitError> {
        if value.is_empty()
            || value.starts_with('-')
            || value
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        Ok(value)
    }

    fn operation(self, args: &[&str]) -> Result<String, GitError> {
        let (stdout, stderr, ok) =
            GitCommand::run_with_timeout(self.0, args, GitCommand::OPERATION_TIMEOUT)?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let message = if stdout.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        Ok(if message.is_empty() {
            "ok".to_string()
        } else {
            message.to_string()
        })
    }

    fn relative_path(self, file: &Path) -> PathBuf {
        RepoRelativePath(self.0).resolve(file)
    }

    fn apply_patch(self, patch: &str, reverse: bool) -> Result<(), GitError> {
        let mut args = vec!["apply"];
        if reverse {
            args.push("-R");
        } else {
            args.push("--cached");
        }
        args.push("--unidiff-zero");
        let output = GitCommand::output_with_input(self.0, &args, patch.as_bytes())?;
        if output.status.success() {
            return Ok(());
        }
        Err(GitCommand::error(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ))
    }

    fn file_operation(self, file: &Path, verb: &[&str]) -> Result<(), GitError> {
        let target = self.relative_path(file);
        let mut command = GitCommand::literal(self.0);
        command.args(verb).arg(&target);
        let output = GitCommand::output(&mut command)?;
        if output.status.success() {
            return Ok(());
        }
        Err(GitCommand::error(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ))
    }

    fn branch_is_current(self, reference: &str) -> bool {
        let Ok((branch, _, true)) =
            GitCommand::read(self.0, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        else {
            return false;
        };
        let branch = branch.trim();
        reference == branch || reference.strip_prefix("refs/heads/") == Some(branch)
    }

    fn index_text(self, target: &Path) -> Result<String, GitError> {
        let spec = Host::index_path_spec(target);

        let mut command = GitCommand::command(self.0);
        command.arg("show").arg(spec);
        let output = GitCommand::output(&mut command)?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Ok(String::new())
    }
}

struct GitBranchFileEntries;

impl GitBranchFileEntries {
    fn parse(output: &[u8], prefix: &Path) -> Vec<GitBranchFileEntry> {
        let fields = output
            .split(|byte| *byte == 0)
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        let mut entries = Vec::new();
        let mut index = 0;
        while index < fields.len() {
            let status = fields[index];
            let Some(change) = Self::change(status.first().copied()) else {
                index += 1;
                continue;
            };
            let moved = matches!(change, GitPathChange::Renamed | GitPathChange::Copied);
            let needed = if moved { 3 } else { 2 };
            if index + needed > fields.len() {
                break;
            }
            let previous = moved.then_some(fields[index + 1]);
            let path = fields[index + needed - 1];
            entries.push(Self::entry(prefix, path, previous, change));
            index += needed;
        }
        entries
    }

    fn change(status: Option<u8>) -> Option<GitPathChange> {
        match status? {
            b'A' => Some(GitPathChange::Added),
            b'M' => Some(GitPathChange::Modified),
            b'D' => Some(GitPathChange::Deleted),
            b'R' => Some(GitPathChange::Renamed),
            b'C' => Some(GitPathChange::Copied),
            b'T' => Some(GitPathChange::TypeChanged),
            b'U' => Some(GitPathChange::Unmerged),
            _ => None,
        }
    }

    fn entry(
        prefix: &Path,
        path: &[u8],
        previous: Option<&[u8]>,
        change: GitPathChange,
    ) -> GitBranchFileEntry {
        let path = prefix.join(GitCommand::path_from_bytes(path));
        let encoded_path = GitCommand::path_bytes(&path);
        let previous = previous.map(|previous| prefix.join(GitCommand::path_from_bytes(previous)));
        GitBranchFileEntry {
            path: path.to_string_lossy().into_owned(),
            path_bytes: encoded_path,
            previous_path: previous
                .as_ref()
                .map(|previous| previous.to_string_lossy().into_owned()),
            previous_path_bytes: previous
                .as_ref()
                .map(|previous| GitCommand::path_bytes(previous)),
            change,
        }
    }
}

struct StartDir<'a>(&'a Path);

impl StartDir<'_> {
    fn path(&self) -> PathBuf {
        if self.0.is_dir() {
            return self.0.to_path_buf();
        }
        self.0
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn has_repository(&self) -> bool {
        self.path()
            .ancestors()
            .any(|directory| directory.join(".git").exists())
    }
}

pub(crate) struct RepoRelativePath<'a>(pub(crate) &'a Path);

impl RepoRelativePath<'_> {
    pub(super) fn resolve(&self, file: &Path) -> PathBuf {
        let root = PathBuf::from(vmux_path::PathIdentity::resolve(self.0));
        if let (Some(parent), Some(leaf)) = (file.parent(), file.file_name()) {
            let resolved_parent = PathBuf::from(vmux_path::PathIdentity::resolve(parent));
            let resolved = resolved_parent.join(leaf);
            if let Ok(relative) = resolved.strip_prefix(&root) {
                return relative.to_path_buf();
            }
        }
        let file = PathBuf::from(vmux_path::PathIdentity::resolve(file));
        file.strip_prefix(&root).unwrap_or(&file).to_path_buf()
    }

    pub(crate) fn has_unignored_changes<'a>(
        self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> bool {
        let mut candidates = Vec::new();
        for path in paths {
            let Ok(relative) = path.strip_prefix(self.0) else {
                return true;
            };
            if relative.as_os_str().is_empty() {
                return true;
            }
            candidates.push(GitCommand::path_bytes(relative));
        }
        if candidates.is_empty() {
            return false;
        }
        let input_capacity = candidates.iter().map(|candidate| candidate.len() + 1).sum();
        let mut input = Vec::with_capacity(input_capacity);
        for candidate in &candidates {
            input.extend_from_slice(candidate);
            input.push(0);
        }
        let Ok(output) =
            GitCommand::output_with_input(self.0, &["check-ignore", "--stdin", "-z"], &input)
        else {
            return true;
        };
        if !matches!(output.status.code(), Some(0 | 1)) {
            return true;
        }
        let ignored = output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(ToOwned::to_owned)
            .collect::<HashSet<_>>();
        candidates
            .iter()
            .any(|candidate| !ignored.contains(candidate))
    }
}

#[cfg(test)]
pub(crate) mod test_repo {
    use super::*;

    pub fn run(dir: &Path, args: &[&str]) {
        let status = GitCommand::command(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    pub fn init() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        run(p, &["init", "-q", "-b", "main"]);
        run(p, &["config", "user.email", "t@example.com"]);
        run(p, &["config", "user.name", "Test"]);
        run(p, &["config", "commit.gpgsign", "false"]);
        dir
    }

    pub fn write(dir: &Path, rel: &str, contents: &str) -> PathBuf {
        let path = dir.join(rel);
        std::fs::write(&path, contents).unwrap();
        path
    }
}

#[cfg(test)]
mod tests;
