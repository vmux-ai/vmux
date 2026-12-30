use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;

pub(crate) use crate::core::command::GitCommand;
use crate::core::parse;
use crate::core::worktree::CheckoutInfo;
#[cfg(any(feature = "ui", test))]
use crate::event::{BranchFileEntry, PathChange};
use crate::event::{FileGitBranch, FileStatus, GitFileStatus};
use crate::platform::IndexPathSpec;

#[cfg(any(feature = "ui", test))]
pub(crate) use branch_files::BranchFiles;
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
pub(crate) use review_window::ReviewWindow;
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

impl Repository {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn discover(file: &Path) -> Result<Self, GitError> {
        RepositoryQuery(file)
            .discover_with_worktree()
            .map(|(repository, _)| repository)
    }
}

impl AsRef<Path> for Repository {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[derive(Clone, Copy)]
pub struct RepositoryQuery<'a>(pub &'a Path);

impl RepositoryQuery<'_> {
    pub fn discover_with_worktree(self) -> Result<(Repository, bool), GitError> {
        let (stdout, stderr, ok) = GitCommand::run(
            &PathBuf::from(StartDir(self.0)),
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
        Ok((Repository(repo_root), git_dir != common_dir))
    }

    pub fn status(self, file: &Path) -> Result<GitFileStatus, GitError> {
        CatalogPage::<GitFileStatus>::try_from((self.0, [file.to_path_buf()].as_slice()))?
            .entries
            .pop()
            .ok_or_else(|| GitError("missing git status result".into()))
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
        Ok(CheckoutInfo::try_from(query.0)?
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
}

impl TryFrom<RepositoryQuery<'_>> for HashSet<String> {
    type Error = GitError;

    fn try_from(query: RepositoryQuery<'_>) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            query.0,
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

    #[cfg(any(feature = "ui", test))]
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
        ResolvedRepoPath::from((self.0, file)).0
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

    fn index_text(self, target: &Path) -> Result<String, GitError> {
        let spec = IndexPathSpec::from(target).0;

        let mut command = GitCommand::command(self.0);
        command.arg("show").arg(spec);
        let output = GitCommand::output(&mut command)?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Ok(String::new())
    }
}

pub(super) struct BranchIsCurrent(pub(super) bool);

impl From<(&Path, &str)> for BranchIsCurrent {
    fn from((root, reference): (&Path, &str)) -> Self {
        let Ok((branch, _, true)) =
            GitCommand::read(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        else {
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
        let path = prefix.join(GitCommand::path_from_bytes(path));
        let encoded_path = GitCommand::path_bytes(&path);
        let previous = previous.map(|previous| prefix.join(GitCommand::path_from_bytes(previous)));
        Self {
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

pub(crate) struct RepoRelativePath<'a>(pub(crate) &'a Path);

impl RepoRelativePath<'_> {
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
    use std::fs;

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
        fs::write(&path, contents).unwrap();
        path
    }
}

#[cfg(test)]
mod tests;
