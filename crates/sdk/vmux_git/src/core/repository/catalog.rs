use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(any(feature = "ui", test))]
use std::sync::Arc;

use crate::core::command::{CommandOutput, CommandText};
use crate::core::parse;
use crate::core::worktree::{BranchChange, BranchHolder, CheckoutInfo};
#[cfg(any(feature = "ui", test))]
use crate::event::BranchFileEntry;
#[cfg(all(feature = "ui", test))]
use crate::event::PathChange;
use crate::event::{BranchEntry, FileStatus, GitFileStatus, RepositorySnapshot};
#[cfg(feature = "ui")]
use crate::event::{CommitEntry, GitCatalog, StashEntry, TagEntry};
#[cfg(feature = "ui")]
use crate::host::watch::GitWatchSubscription;
use crate::platform::PlatformPathBytes;
#[cfg(any(feature = "ui", test))]
use crate::state::BranchFilesPagePatch;

#[cfg(feature = "ui")]
use super::snapshot::{RemoteBranches, RepositoryStashes, RepositoryTags};
use super::{GitError, ResolvedRepoPath};

#[derive(Clone)]
pub(crate) struct RepositorySummary {
    pub(crate) snapshot: RepositorySnapshot,
    #[cfg(feature = "ui")]
    pub(crate) watch: GitWatchSubscription,
}

#[cfg(feature = "ui")]
pub(crate) enum GitCatalogPage {
    #[cfg(feature = "ui")]
    LocalBranches(Vec<BranchEntry>, bool),
    #[cfg(feature = "ui")]
    RemoteBranches(Vec<BranchEntry>, bool),
    #[cfg(feature = "ui")]
    Tags(Vec<TagEntry>, bool),
    #[cfg(feature = "ui")]
    Commits(Vec<CommitEntry>, bool),
    #[cfg(feature = "ui")]
    Stashes(Vec<StashEntry>, bool),
}

#[cfg(feature = "ui")]
impl TryFrom<(&Path, GitCatalog, &str, usize, usize)> for GitCatalogPage {
    type Error = GitError;

    fn try_from(
        (path, catalog, current_branch, offset, limit): (&Path, GitCatalog, &str, usize, usize),
    ) -> Result<Self, Self::Error> {
        match catalog {
            GitCatalog::LocalBranches => {
                let branches =
                    CatalogPage::<BranchEntry>::try_from((path, current_branch))?.entries;
                let page = CatalogPage::from((branches, offset, limit));
                Ok(Self::LocalBranches(page.entries, page.has_more))
            }
            GitCatalog::RemoteBranches => {
                let page = CatalogPage::from((RemoteBranches::try_from(path)?.0, offset, limit));
                Ok(Self::RemoteBranches(page.entries, page.has_more))
            }
            GitCatalog::Tags => {
                let page = CatalogPage::from((RepositoryTags::try_from(path)?.0, offset, limit));
                Ok(Self::Tags(page.entries, page.has_more))
            }
            GitCatalog::Commits => {
                let page = CatalogPage::<CommitEntry>::try_from((path, offset, limit))?;
                Ok(Self::Commits(page.entries, page.has_more))
            }
            GitCatalog::Stashes => {
                let page = CatalogPage::from((RepositoryStashes::try_from(path)?.0, offset, limit));
                Ok(Self::Stashes(page.entries, page.has_more))
            }
        }
    }
}

pub(crate) struct CatalogPage<T> {
    pub(crate) entries: Vec<T>,
    #[cfg(feature = "ui")]
    pub(crate) has_more: bool,
}

impl TryFrom<(&Path, &[PathBuf])> for CatalogPage<GitFileStatus> {
    type Error = GitError;

    fn try_from((path, files): (&Path, &[PathBuf])) -> Result<Self, Self::Error> {
        let output = CommandOutput::try_from((
            path,
            [
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ]
            .as_slice(),
        ))?
        .0;
        if !output.status.success() {
            return Err(GitError(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let repo_root = path.to_string_lossy().into_owned();
        let parsed = parse::ParsedStatuses::from(output.stdout.as_slice());
        let entries = files
            .iter()
            .map(|file| {
                let target = ResolvedRepoPath::from((path, file.as_path())).0;
                GitFileStatus {
                    path: file.to_string_lossy().into_owned(),
                    branch: parsed.branch.clone(),
                    ahead: parsed.ahead,
                    behind: parsed.behind,
                    has_upstream: parsed.has_upstream,
                    file_status: parsed
                        .file_statuses
                        .get(&PlatformPathBytes::from(target.as_path()).0)
                        .copied()
                        .unwrap_or(FileStatus::Clean),
                    staged_count: parsed.staged_count,
                    repo_root: repo_root.clone(),
                }
            })
            .collect();
        Ok(Self {
            entries,
            #[cfg(feature = "ui")]
            has_more: false,
        })
    }
}

#[cfg(feature = "ui")]
impl<T> From<(Vec<T>, usize, usize)> for CatalogPage<T> {
    fn from((entries, offset, limit): (Vec<T>, usize, usize)) -> Self {
        let has_more = offset.saturating_add(limit) < entries.len();
        let entries = entries.into_iter().skip(offset).take(limit).collect();
        Self { entries, has_more }
    }
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, Default)]
pub(crate) struct BranchFilesCatalog(pub(crate) Arc<BranchFilesCatalogData>);

#[cfg(any(feature = "ui", test))]
#[derive(Default)]
pub(crate) struct BranchFilesCatalogData {
    pub(crate) files: Vec<BranchFileEntry>,
    #[cfg(feature = "ui")]
    pub(crate) source: PathBuf,
    #[cfg(feature = "ui")]
    pub(crate) base_ref: String,
    #[cfg(feature = "ui")]
    pub(crate) merge_base: String,
}

#[cfg(any(feature = "ui", test))]
impl From<(&BranchFilesCatalog, usize, usize)> for BranchFilesPagePatch {
    fn from((catalog, offset, limit): (&BranchFilesCatalog, usize, usize)) -> Self {
        let end = offset.saturating_add(limit).min(catalog.0.files.len());
        Self {
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
            files: catalog
                .0
                .files
                .get(offset..end)
                .unwrap_or_default()
                .to_vec(),
            total: u32::try_from(catalog.0.files.len()).unwrap_or(u32::MAX),
            has_more: end < catalog.0.files.len(),
        }
    }
}

#[cfg(all(feature = "ui", test))]
impl BranchFilesCatalog {
    pub(crate) fn for_paths(paths: Vec<Vec<u8>>) -> Self {
        Self(Arc::new(BranchFilesCatalogData {
            files: paths
                .into_iter()
                .map(|path_bytes| BranchFileEntry {
                    path: String::from_utf8_lossy(&path_bytes).into_owned(),
                    path_bytes,
                    previous_path: None,
                    previous_path_bytes: None,
                    change: PathChange::Modified,
                })
                .collect(),
            ..Default::default()
        }))
    }
}

impl TryFrom<(&Path, &str)> for CatalogPage<BranchEntry> {
    type Error = GitError;

    fn try_from((root, current): (&Path, &str)) -> Result<Self, Self::Error> {
        let checkout = CheckoutInfo::try_from(root)?;
        let mut holders = Vec::<BranchHolder>::try_from(&checkout)?;
        if let Some(holder) = holders.iter_mut().find(|holder| holder.branch == current)
            && let Some(path) = holder.checkout.as_ref()
        {
            holder.change = BranchChange::from((root, path.as_path(), holder.branch.as_str()));
        }
        let holders = holders
            .into_iter()
            .map(|holder| (holder.branch.clone(), holder))
            .collect::<HashMap<_, _>>();
        let (_, _, has_head) = CommandText::from(CommandOutput::try_from((
            root,
            ["rev-parse", "--verify", "HEAD"].as_slice(),
        ))?)
        .0;
        let format = if has_head {
            "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(objectname:short)%00%(ahead-behind:HEAD)"
        } else {
            "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(objectname:short)%00"
        };
        let (stdout, stderr, ok) = CommandText::from(CommandOutput::try_from((
            root,
            [
                "for-each-ref",
                "--sort=-committerdate",
                format,
                "refs/heads",
            ]
            .as_slice(),
        ))?)
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        let mut branches = Vec::new();
        for line in stdout.lines() {
            let fields = line.split('\0').collect::<Vec<_>>();
            if fields.len() != 5 {
                continue;
            }
            let BranchRelation(ahead, behind) = BranchRelation::from(fields[4]);
            let holder = holders.get(fields[0]);
            let change = holder.map(|holder| holder.change).unwrap_or_default();
            branches.push(BranchEntry {
                name: fields[0].to_string(),
                current: fields[1] == "*",
                upstream: fields[2].to_string(),
                checkout: holder
                    .and_then(|holder| holder.checkout.as_ref())
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                short_sha: fields[3].to_string(),
                ahead,
                behind,
                changed_files: change.changed_files,
                insertions: change.insertions,
                deletions: change.deletions,
            });
        }
        if branches.is_empty() && !current.is_empty() && current != "(detached)" {
            branches.push(BranchEntry {
                name: current.to_string(),
                current: true,
                upstream: String::new(),
                checkout: root.to_string_lossy().into_owned(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            });
        }
        branches.sort_by_key(|branch| (!branch.current, branch.checkout.is_empty()));
        Ok(Self {
            entries: branches,
            #[cfg(feature = "ui")]
            has_more: false,
        })
    }
}

pub(super) struct BranchRelation(pub(super) u32, pub(super) u32);

impl From<&str> for BranchRelation {
    fn from(value: &str) -> Self {
        let mut counts = value.split_whitespace();
        let ahead = counts
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        let behind = counts
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        Self(ahead, behind)
    }
}
