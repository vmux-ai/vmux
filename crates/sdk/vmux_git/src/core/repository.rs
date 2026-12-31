use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;

#[cfg(test)]
pub(crate) use crate::core::command::GitCommand;
pub(crate) use crate::core::command::{CommandOutput, CommandText};
use crate::core::parse;
use crate::core::worktree::{BranchHolder, CheckoutInfo};
#[cfg(any(feature = "ui", test))]
use crate::event::{BranchFileEntry, PathChange};
use crate::event::{FileGitBranch, FileStatus, GitFileStatus};
#[cfg(any(feature = "ui", test))]
use crate::platform::PlatformPath;
use crate::platform::PlatformPathBytes;

pub(crate) use catalog::CatalogPage;
#[cfg(feature = "ui")]
pub(crate) use catalog::{BranchFilesCatalog, GitCatalogPage, RepositorySummary};
pub use operations::WorkingTreeOperations;
#[cfg(feature = "ui")]
pub(crate) use review_diff::DiffSource;
#[cfg(feature = "ui")]
pub(crate) use review_index::ContentDiff;
pub use review_window::RepositoryDiff;
#[cfg(any(feature = "ui", test))]
pub(crate) use review_window::{ReviewDiffWindow, ReviewWindow};
pub use snapshot::RepositorySnapshot;
#[cfg(any(feature = "ui", test))]
pub(crate) use snapshot::RequestPath;

mod branch_diff;
#[cfg(any(feature = "ui", test))]
mod branch_files;
pub(crate) mod branch_highlight;
#[cfg(any(feature = "ui", test))]
mod branch_paths;
mod branch_spool;
#[cfg(any(feature = "ui", test))]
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
pub struct Repository(pub PathBuf);

impl From<PathBuf> for Repository {
    fn from(root: PathBuf) -> Self {
        Self(root)
    }
}

impl From<String> for Repository {
    fn from(root: String) -> Self {
        Self(PathBuf::from(root))
    }
}

impl TryFrom<&Path> for Repository {
    type Error = GitError;

    fn try_from(file: &Path) -> Result<Self, Self::Error> {
        <(Self, bool)>::try_from(RepositoryQuery(file)).map(|(repository, _)| repository)
    }
}

impl AsRef<Path> for Repository {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[derive(Clone, Copy)]
pub struct RepositoryQuery<'a>(pub &'a Path);

impl TryFrom<RepositoryQuery<'_>> for (Repository, bool) {
    type Error = GitError;

    fn try_from(query: RepositoryQuery<'_>) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = CommandText::try_from((
            PathBuf::from(StartDir(query.0)).as_path(),
            [
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-dir",
                "--git-common-dir",
            ]
            .as_slice(),
        ))?
        .0;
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
        Ok((Repository(repo_root), git_dir != common_dir))
    }
}

impl From<RepositoryQuery<'_>> for bool {
    fn from(query: RepositoryQuery<'_>) -> Self {
        PathBuf::from(StartDir(query.0))
            .ancestors()
            .any(|directory| directory.join(".git").exists())
    }
}

impl From<RepositoryQuery<'_>> for GitFileStatus {
    fn from(query: RepositoryQuery<'_>) -> Self {
        Self {
            path: query.0.to_string_lossy().into_owned(),
            branch: String::new(),
            ahead: 0,
            behind: 0,
            has_upstream: false,
            file_status: FileStatus::Clean,
            staged_count: 0,
            repo_root: String::new(),
        }
    }
}

impl TryFrom<RepositoryQuery<'_>> for Vec<FileGitBranch> {
    type Error = GitError;

    fn try_from(query: RepositoryQuery<'_>) -> Result<Self, Self::Error> {
        Ok(
            Vec::<BranchHolder>::try_from(&CheckoutInfo::try_from(query.0)?)?
                .into_iter()
                .map(|branch| {
                    let checkout = branch
                        .checkout
                        .as_deref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    FileGitBranch {
                        name: branch.branch,
                        checkout,
                    }
                })
                .collect(),
        )
    }
}

impl TryFrom<RepositoryQuery<'_>> for HashSet<String> {
    type Error = GitError;

    fn try_from(query: RepositoryQuery<'_>) -> Result<Self, Self::Error> {
        let output = CommandOutput::try_from((
            query.0,
            ["status", "--porcelain=v2", "-z", "--untracked-files=all"].as_slice(),
        ))?
        .0;
        if !output.status.success() {
            return Err(GitError(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        Ok(
            HashMap::<String, FileStatus>::from(parse::ParsedStatuses::from(
                output.stdout.as_slice(),
            ))
            .into_keys()
            .collect(),
        )
    }
}

pub(super) struct BranchIsCurrent(pub(super) bool);

impl From<(&Path, &str)> for BranchIsCurrent {
    fn from((root, reference): (&Path, &str)) -> Self {
        let Ok(output) = CommandOutput::try_from((
            root,
            ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
        )) else {
            return Self(false);
        };
        let (branch, _, true) = CommandText::from(output).0 else {
            return Self(false);
        };
        let branch = branch.trim();
        Self(reference == branch || reference.strip_prefix("refs/heads/") == Some(branch))
    }
}

#[cfg(any(feature = "ui", test))]
pub(super) struct GitBranchFileEntries(pub(super) Vec<BranchFileEntry>);

#[cfg(any(feature = "ui", test))]
impl From<(&Path, &[u8])> for GitBranchFileEntries {
    fn from((prefix, output): (&Path, &[u8])) -> Self {
        let fields = output
            .split(|byte| *byte == 0)
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        let mut entries = Vec::new();
        let mut index = 0;
        while index < fields.len() {
            let status = fields[index];
            let change = match status.first().copied() {
                Some(b'A') => PathChange::Added,
                Some(b'M') => PathChange::Modified,
                Some(b'D') => PathChange::Deleted,
                Some(b'R') => PathChange::Renamed,
                Some(b'C') => PathChange::Copied,
                Some(b'T') => PathChange::TypeChanged,
                Some(b'U') => PathChange::Unmerged,
                _ => {
                    index += 1;
                    continue;
                }
            };
            let moved = matches!(change, PathChange::Renamed | PathChange::Copied);
            let needed = if moved { 3 } else { 2 };
            if index + needed > fields.len() {
                break;
            }
            let previous = moved.then_some(fields[index + 1]);
            let path = fields[index + needed - 1];
            entries.push(BranchFileEntry::from((prefix, path, previous, change)));
            index += needed;
        }
        Self(entries)
    }
}

#[cfg(any(feature = "ui", test))]
impl From<(&Path, &[u8], Option<&[u8]>, PathChange)> for BranchFileEntry {
    fn from((prefix, path, previous, change): (&Path, &[u8], Option<&[u8]>, PathChange)) -> Self {
        let path = prefix.join(PlatformPath::from(path).0);
        let encoded_path = PlatformPathBytes::from(path.as_path()).0;
        let previous = previous.map(|previous| prefix.join(PlatformPath::from(previous).0));
        Self {
            path: path.to_string_lossy().into_owned(),
            path_bytes: encoded_path,
            previous_path: previous
                .as_ref()
                .map(|previous| previous.to_string_lossy().into_owned()),
            previous_path_bytes: previous
                .as_ref()
                .map(|previous| PlatformPathBytes::from(previous.as_path()).0),
            change,
        }
    }
}

struct StartDir<'a>(&'a Path);

impl From<StartDir<'_>> for PathBuf {
    fn from(start: StartDir<'_>) -> Self {
        if start.0.is_dir() {
            return start.0.to_path_buf();
        }
        start
            .0
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

pub(super) struct ResolvedRepoPath(pub(super) PathBuf);

impl From<(&Path, &Path)> for ResolvedRepoPath {
    fn from((root, file): (&Path, &Path)) -> Self {
        let root = PathBuf::from(vmux_path::PathIdentity::resolve(root));
        if let (Some(parent), Some(leaf)) = (file.parent(), file.file_name()) {
            let resolved_parent = PathBuf::from(vmux_path::PathIdentity::resolve(parent));
            let resolved = resolved_parent.join(leaf);
            if let Ok(relative) = resolved.strip_prefix(&root) {
                return Self(relative.to_path_buf());
            }
        }
        let file = PathBuf::from(vmux_path::PathIdentity::resolve(file));
        Self(file.strip_prefix(&root).unwrap_or(&file).to_path_buf())
    }
}

pub(crate) struct RepoRelativePath<'a, I>(pub(crate) &'a Path, pub(crate) I);

impl<'a, I: IntoIterator<Item = &'a Path>> From<RepoRelativePath<'_, I>> for bool {
    fn from(RepoRelativePath(root, paths): RepoRelativePath<'_, I>) -> Self {
        let mut candidates = Vec::new();
        for path in paths {
            let Ok(relative) = path.strip_prefix(root) else {
                return true;
            };
            if relative.as_os_str().is_empty() {
                return true;
            }
            candidates.push(PlatformPathBytes::from(relative).0);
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
        let Ok(CommandOutput(output)) = CommandOutput::try_from((
            root,
            ["check-ignore", "--stdin", "-z"].as_slice(),
            input.as_slice(),
        )) else {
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
    use std::fs;

    use super::*;

    pub fn run(dir: &Path, args: &[&str]) {
        let status = GitCommand::from(dir)
            .0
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
        fs::write(&path, contents).unwrap();
        path
    }
}

#[cfg(test)]
mod tests;
