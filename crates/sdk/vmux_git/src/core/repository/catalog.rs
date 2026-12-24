use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(any(feature = "ui", test))]
use std::sync::Arc;

use crate::core::command::GitCommand;
use crate::core::parse;
use crate::core::worktree::{BranchChange, CheckoutInfo};
#[cfg(any(feature = "ui", test))]
use crate::event::GitBranchFileEntry;
#[cfg(all(feature = "ui", test))]
use crate::event::GitPathChange;
use crate::event::{GitBranchEntry, GitFileStatus, GitRepositorySnapshot};
#[cfg(feature = "ui")]
use crate::event::{GitCatalog, GitCommitEntry, GitStashEntry, GitTagEntry};

use super::{GitError, RepoRelativePath};

#[cfg(any(feature = "ui", test))]
pub(crate) struct BranchFilesPage {
    pub(crate) files: Vec<GitBranchFileEntry>,
    pub(crate) total: u32,
    pub(crate) has_more: bool,
}

#[derive(Clone)]
pub(crate) struct RepositorySummary {
    pub(crate) snapshot: GitRepositorySnapshot,
    #[cfg(feature = "ui")]
    pub(crate) watch: crate::host::watch::GitWatchSubscription,
}

pub(crate) enum GitCatalogPage {
    #[cfg(feature = "ui")]
    LocalBranches(Vec<GitBranchEntry>, bool),
    #[cfg(feature = "ui")]
    RemoteBranches(Vec<GitBranchEntry>, bool),
    #[cfg(feature = "ui")]
    Tags(Vec<GitTagEntry>, bool),
    #[cfg(feature = "ui")]
    Commits(Vec<GitCommitEntry>, bool),
    #[cfg(feature = "ui")]
    Stashes(Vec<GitStashEntry>, bool),
}

impl GitCatalogPage {
    #[cfg(feature = "ui")]
    pub(crate) fn load(
        path: &Path,
        catalog: GitCatalog,
        current_branch: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Self, GitError> {
        match catalog {
            GitCatalog::LocalBranches => {
                let page = CatalogPage::from_all(
                    GitBranchEntry::local(path, current_branch)?,
                    offset,
                    limit,
                );
                Ok(Self::LocalBranches(page.entries, page.has_more))
            }
            GitCatalog::RemoteBranches => {
                let page = CatalogPage::from_all(GitBranchEntry::remote(path)?, offset, limit);
                Ok(Self::RemoteBranches(page.entries, page.has_more))
            }
            GitCatalog::Tags => {
                let page = CatalogPage::from_all(GitTagEntry::list(path)?, offset, limit);
                Ok(Self::Tags(page.entries, page.has_more))
            }
            GitCatalog::Commits => {
                let page = GitCommitEntry::page(path, offset, limit)?;
                Ok(Self::Commits(page.entries, page.has_more))
            }
            GitCatalog::Stashes => {
                let page = CatalogPage::from_all(GitStashEntry::list(path)?, offset, limit);
                Ok(Self::Stashes(page.entries, page.has_more))
            }
        }
    }

    pub(crate) fn statuses(path: &Path, files: &[PathBuf]) -> Result<Vec<GitFileStatus>, GitError> {
        let (stdout, stderr, ok) = GitCommand::read_bytes(
            path,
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
        let repo_root = path.to_string_lossy().into_owned();
        let parsed = parse::ParsedStatuses::parse(&stdout);
        Ok(files
            .iter()
            .map(|file| {
                let target = RepoRelativePath(path).resolve(file);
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

#[cfg(feature = "ui")]
#[derive(Clone)]
pub(crate) enum GitCatalogSnapshot {
    LocalBranches(Vec<GitBranchEntry>),
    RemoteBranches(Vec<GitBranchEntry>),
    Tags(Vec<GitTagEntry>),
    Stashes(Vec<GitStashEntry>),
}

#[cfg(feature = "ui")]
impl GitCatalogSnapshot {
    pub(crate) fn load(
        path: &Path,
        catalog: GitCatalog,
        current_branch: &str,
    ) -> Result<Option<Self>, GitError> {
        match catalog {
            GitCatalog::LocalBranches => Ok(Some(Self::LocalBranches(GitBranchEntry::local(
                path,
                current_branch,
            )?))),
            GitCatalog::RemoteBranches => {
                Ok(Some(Self::RemoteBranches(GitBranchEntry::remote(path)?)))
            }
            GitCatalog::Tags => Ok(Some(Self::Tags(GitTagEntry::list(path)?))),
            GitCatalog::Stashes => Ok(Some(Self::Stashes(GitStashEntry::list(path)?))),
            GitCatalog::Commits => Ok(None),
        }
    }

    pub(crate) fn page(&self, offset: usize, limit: usize) -> GitCatalogPage {
        match self {
            Self::LocalBranches(entries) => {
                let page = CatalogPage::from_slice(entries, offset, limit);
                GitCatalogPage::LocalBranches(page.entries, page.has_more)
            }
            Self::RemoteBranches(entries) => {
                let page = CatalogPage::from_slice(entries, offset, limit);
                GitCatalogPage::RemoteBranches(page.entries, page.has_more)
            }
            Self::Tags(entries) => {
                let page = CatalogPage::from_slice(entries, offset, limit);
                GitCatalogPage::Tags(page.entries, page.has_more)
            }
            Self::Stashes(entries) => {
                let page = CatalogPage::from_slice(entries, offset, limit);
                GitCatalogPage::Stashes(page.entries, page.has_more)
            }
        }
    }
}

pub(super) struct CatalogPage<T> {
    pub(super) entries: Vec<T>,
    #[cfg(feature = "ui")]
    pub(super) has_more: bool,
}

#[cfg(feature = "ui")]
impl<T> CatalogPage<T> {
    pub(super) fn from_all(entries: Vec<T>, offset: usize, limit: usize) -> Self {
        let has_more = offset.saturating_add(limit) < entries.len();
        let entries = entries.into_iter().skip(offset).take(limit).collect();
        Self { entries, has_more }
    }

    fn from_slice(entries: &[T], offset: usize, limit: usize) -> Self
    where
        T: Clone,
    {
        let end = offset.saturating_add(limit).min(entries.len());
        Self {
            entries: entries.get(offset..end).unwrap_or_default().to_vec(),
            has_more: end < entries.len(),
        }
    }
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, Default)]
pub(crate) struct BranchFilesCatalog(pub(super) Arc<BranchFilesCatalogData>);

#[cfg(any(feature = "ui", test))]
#[derive(Default)]
pub(super) struct BranchFilesCatalogData {
    pub(super) files: Vec<GitBranchFileEntry>,
    #[cfg(feature = "ui")]
    pub(super) source: PathBuf,
    #[cfg(feature = "ui")]
    pub(super) base_ref: String,
    #[cfg(feature = "ui")]
    pub(super) merge_base: String,
}

#[cfg(any(feature = "ui", test))]
impl BranchFilesCatalog {
    pub(crate) fn page(&self, offset: usize, limit: usize) -> BranchFilesPage {
        let end = offset.saturating_add(limit).min(self.0.files.len());
        BranchFilesPage {
            files: self.0.files.get(offset..end).unwrap_or_default().to_vec(),
            total: u32::try_from(self.0.files.len()).unwrap_or(u32::MAX),
            has_more: end < self.0.files.len(),
        }
    }

    #[cfg(feature = "ui")]
    pub(crate) fn len(&self) -> usize {
        self.0.files.len()
    }

    #[cfg(feature = "ui")]
    pub(crate) fn path(&self, index: usize) -> Option<&[u8]> {
        self.0
            .files
            .get(index)
            .map(|entry| entry.path_bytes.as_slice())
    }

    #[cfg(feature = "ui")]
    pub(crate) fn contains(&self, path: &[u8]) -> bool {
        self.position(path).is_some()
    }

    #[cfg(feature = "ui")]
    pub(crate) fn position(&self, path: &[u8]) -> Option<usize> {
        for (index, entry) in self.0.files.iter().enumerate() {
            if entry.path_bytes == path {
                return Some(index);
            }
        }
        None
    }

    #[cfg(feature = "ui")]
    pub(crate) fn path_labels(&self) -> Vec<String> {
        self.0
            .files
            .iter()
            .map(|entry| entry.path.clone())
            .collect()
    }

    #[cfg(feature = "ui")]
    pub(crate) fn source(&self) -> &Path {
        &self.0.source
    }

    #[cfg(feature = "ui")]
    pub(crate) fn merge_base(&self) -> &str {
        &self.0.merge_base
    }

    #[cfg(feature = "ui")]
    pub(crate) fn base_ref(&self) -> &str {
        &self.0.base_ref
    }

    #[cfg(all(feature = "ui", test))]
    pub(crate) fn for_paths(paths: Vec<Vec<u8>>) -> Self {
        Self(Arc::new(BranchFilesCatalogData {
            files: paths
                .into_iter()
                .map(|path_bytes| GitBranchFileEntry {
                    path: String::from_utf8_lossy(&path_bytes).into_owned(),
                    path_bytes,
                    previous_path: None,
                    previous_path_bytes: None,
                    change: GitPathChange::Modified,
                })
                .collect(),
            ..Default::default()
        }))
    }
}

impl GitBranchEntry {
    pub(super) fn local(root: &Path, current: &str) -> Result<Vec<Self>, GitError> {
        let checkout = CheckoutInfo::try_from(root)?;
        let mut holders = checkout.branch_holders()?;
        if let Some(holder) = holders.iter_mut().find(|holder| holder.branch == current)
            && let Some(path) = holder.checkout.as_ref()
        {
            holder.change = BranchChange::for_branch(root, path, holder.branch.as_str());
        }
        let holders = holders
            .into_iter()
            .map(|holder| (holder.branch.clone(), holder))
            .collect::<HashMap<_, _>>();
        let (_, _, has_head) = GitCommand::read(root, &["rev-parse", "--verify", "HEAD"])?;
        let format = if has_head {
            "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(objectname:short)%00%(ahead-behind:HEAD)"
        } else {
            "--format=%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(objectname:short)%00"
        };
        let (stdout, stderr, ok) = GitCommand::read(
            root,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                format,
                "refs/heads",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let mut branches = Vec::new();
        for line in stdout.lines() {
            let fields = line.split('\0').collect::<Vec<_>>();
            if fields.len() != 5 {
                continue;
            }
            let (ahead, behind) = Self::relation(fields[4]);
            let holder = holders.get(fields[0]);
            let change = holder.map(|holder| holder.change).unwrap_or_default();
            branches.push(Self {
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
            branches.push(Self {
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
        Ok(branches)
    }

    pub(super) fn relation(value: &str) -> (u32, u32) {
        let mut counts = value.split_whitespace();
        let ahead = counts
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        let behind = counts
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        (ahead, behind)
    }
}
