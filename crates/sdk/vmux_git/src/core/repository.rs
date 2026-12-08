use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;

use crate::core::parse;
use crate::core::worktree::CheckoutInfo;
pub(crate) use crate::driver::GitCommand;
use crate::event::{
    FileGitBranch, FileStatus, GitBranchEntry, GitBranchFileEntry, GitCatalog, GitCommitEntry,
    GitFileStatus, GitPathChange, GitStashEntry, GitTagEntry,
};

use catalog::CatalogPage;
#[cfg(feature = "host")]
pub(crate) use catalog::{BranchFilesCatalog, BranchFilesPage, RepositorySummary};
pub(crate) use catalog::{GitCatalogPage, GitCatalogSnapshot};
#[cfg(feature = "host")]
pub(crate) use review_diff::DiffSource;
#[cfg(feature = "host")]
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
        GitRepositoryOps::discover_with_worktree(file).map(|(repository, _)| repository)
    }
}

#[derive(Clone, Copy)]
pub struct GitRepositoryOps<'a>(pub &'a GitRepository);

impl<'a> GitRepositoryOps<'a> {
    pub(crate) fn discover_with_worktree(file: &Path) -> Result<(GitRepository, bool), GitError> {
        let (stdout, stderr, ok) = GitCommand::run(
            &StartDir::path(file),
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
        Ok((GitRepository(repo_root), git_dir != common_dir))
    }

    pub fn path(self) -> &'a Path {
        &self.0.0
    }

    pub fn has_repository(file: &Path) -> bool {
        StartDir::has_repository(file)
    }

    pub(crate) fn non_repository_status(path: &Path) -> GitFileStatus {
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

    pub fn status(self, file: &Path) -> Result<GitFileStatus, GitError> {
        GitRepositoryCatalog(self.0)
            .statuses(&[file.to_path_buf()])?
            .pop()
            .ok_or_else(|| GitError("missing git status result".into()))
    }

    pub(crate) fn file_branches(self) -> Result<Vec<FileGitBranch>, GitError> {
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

    pub fn file_statuses(self) -> Result<HashMap<String, FileStatus>, GitError> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            &self.0.0,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        )?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        Ok(parse::ParsedStatuses::parse(&stdout).into_file_statuses())
    }

    pub fn dirty_paths(self) -> Result<HashSet<String>, GitError> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            &self.0.0,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        )?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        Ok(parse::ParsedStatuses::changed_paths(&stdout))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GitRepositoryCatalog<'a>(pub(crate) &'a GitRepository);

impl GitRepositoryCatalog<'_> {
    pub(crate) fn catalog_page(
        self,
        catalog: GitCatalog,
        current_branch: &str,
        offset: usize,
        limit: usize,
    ) -> Result<GitCatalogPage, GitError> {
        let path = &self.0.0;
        match catalog {
            GitCatalog::LocalBranches => {
                let page = CatalogPage::from_all(
                    GitBranchEntry::local(path, current_branch)?,
                    offset,
                    limit,
                );
                Ok(GitCatalogPage::LocalBranches(page.entries, page.has_more))
            }
            GitCatalog::RemoteBranches => {
                let page = CatalogPage::from_all(GitBranchEntry::remote(path)?, offset, limit);
                Ok(GitCatalogPage::RemoteBranches(page.entries, page.has_more))
            }
            GitCatalog::Tags => {
                let page = CatalogPage::from_all(GitTagEntry::list(path)?, offset, limit);
                Ok(GitCatalogPage::Tags(page.entries, page.has_more))
            }
            GitCatalog::Commits => {
                let page = GitCommitEntry::page(path, offset, limit)?;
                Ok(GitCatalogPage::Commits(page.entries, page.has_more))
            }
            GitCatalog::Stashes => {
                let page = CatalogPage::from_all(GitStashEntry::list(path)?, offset, limit);
                Ok(GitCatalogPage::Stashes(page.entries, page.has_more))
            }
        }
    }

    pub(crate) fn catalog_snapshot(
        self,
        catalog: GitCatalog,
        current_branch: &str,
    ) -> Result<Option<GitCatalogSnapshot>, GitError> {
        let path = &self.0.0;
        match catalog {
            GitCatalog::LocalBranches => Ok(Some(GitCatalogSnapshot::LocalBranches(
                GitBranchEntry::local(path, current_branch)?,
            ))),
            GitCatalog::RemoteBranches => Ok(Some(GitCatalogSnapshot::RemoteBranches(
                GitBranchEntry::remote(path)?,
            ))),
            GitCatalog::Tags => Ok(Some(GitCatalogSnapshot::Tags(GitTagEntry::list(path)?))),
            GitCatalog::Stashes => Ok(Some(GitCatalogSnapshot::Stashes(GitStashEntry::list(
                path,
            )?))),
            GitCatalog::Commits => Ok(None),
        }
    }

    pub(crate) fn statuses(self, files: &[PathBuf]) -> Result<Vec<GitFileStatus>, GitError> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            &self.0.0,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        )?;
        if !ok {
            return Err(GitError(stderr.trim().to_string()));
        }
        let repo_root = self.0.0.to_string_lossy().into_owned();
        let parsed = parse::ParsedStatuses::parse(&stdout);
        Ok(files
            .iter()
            .map(|file| {
                let target = GitRepositoryCmd(self.0).relative_path(file);
                GitFileStatus {
                    path: file.to_string_lossy().into_owned(),
                    branch: parsed.branch.clone(),
                    ahead: parsed.ahead,
                    behind: parsed.behind,
                    has_upstream: parsed.has_upstream,
                    file_status: parsed.file_status(&GitCommand::path_bytes(&target)),
                    staged_count: parsed.staged_count,
                    repo_root: repo_root.clone(),
                }
            })
            .collect())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GitRepositoryIgnore<'a>(pub(crate) &'a GitRepository);

impl GitRepositoryIgnore<'_> {
    pub(crate) fn has_unignored_changes<'a>(
        self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> bool {
        let mut candidates = Vec::new();
        for path in paths {
            let Ok(relative) = path.strip_prefix(&self.0.0) else {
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
            GitCommand::output_with_input(&self.0.0, &["check-ignore", "--stdin", "-z"], &input)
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

    pub(crate) fn config_path(self) -> Result<PathBuf, GitError> {
        let (stdout, stderr, ok) = GitCommand::read(
            &self.0.0,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "config",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let path = stdout.trim();
        if path.is_empty() {
            return Err(GitError("git config path is empty".to_string()));
        }
        Ok(PathBuf::from(path))
    }
}

#[derive(Clone, Copy)]
struct GitRepositoryCmd<'a>(&'a GitRepository);

impl GitRepositoryCmd<'_> {
    fn run(self, args: &[&str]) -> Result<String, GitError> {
        let (stdout, stderr, ok) =
            GitCommand::run_with_timeout(&self.0.0, args, GitCommand::OPERATION_TIMEOUT)?;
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
            GitCommand::run_with_timeout(&self.0.0, args, GitCommand::OPERATION_TIMEOUT)?;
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
        RepoRelativePath(&self.0.0).resolve(file)
    }

    fn apply_patch(self, patch: &str, reverse: bool) -> Result<(), GitError> {
        let mut args = vec!["apply"];
        if reverse {
            args.push("-R");
        } else {
            args.push("--cached");
        }
        args.push("--unidiff-zero");
        let output = GitCommand::output_with_input(&self.0.0, &args, patch.as_bytes())?;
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
        let mut command = GitCommand::literal(&self.0.0);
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
            GitCommand::read(&self.0.0, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        else {
            return false;
        };
        let branch = branch.trim();
        reference == branch || reference.strip_prefix("refs/heads/") == Some(branch)
    }

    fn index_text(self, target: &Path) -> Result<String, GitError> {
        #[cfg(unix)]
        let spec = {
            let mut bytes = vec![b':'];
            bytes.extend_from_slice(target.as_os_str().as_bytes());
            OsString::from_vec(bytes)
        };
        #[cfg(not(unix))]
        let spec = OsString::from(format!(":{}", target.to_string_lossy()));

        let mut command = GitCommand::command(&self.0.0);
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

struct StartDir<'a>(#[allow(dead_code)] &'a GitRepository);

impl StartDir<'_> {
    fn path(file: &Path) -> PathBuf {
        if file.is_dir() {
            return file.to_path_buf();
        }
        file.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn has_repository(file: &Path) -> bool {
        Self::path(file)
            .ancestors()
            .any(|directory| directory.join(".git").exists())
    }
}

struct RepoRelativePath<'a>(&'a Path);

impl RepoRelativePath<'_> {
    fn resolve(&self, file: &Path) -> PathBuf {
        let root = vmux_path::PathIdentity::resolve(self.0).into_path_buf();
        if let (Some(parent), Some(leaf)) = (file.parent(), file.file_name()) {
            let resolved_parent = vmux_path::PathIdentity::resolve(parent).into_path_buf();
            let resolved = resolved_parent.join(leaf);
            if let Ok(relative) = resolved.strip_prefix(&root) {
                return relative.to_path_buf();
            }
        }
        let file = vmux_path::PathIdentity::resolve(file).into_path_buf();
        file.strip_prefix(&root).unwrap_or(&file).to_path_buf()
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
