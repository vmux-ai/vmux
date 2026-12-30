use std::path::Path;
#[cfg(any(feature = "ui", test))]
use std::path::PathBuf;

use crate::core::command::GitCommand;
use crate::core::parse;
use crate::core::worktree::{BaseRef, RepoInfo};
use crate::event::{
    BranchEntry, CommitEntry, RepositorySnapshot as SnapshotData, StashEntry, TagEntry,
};
#[cfg(feature = "ui")]
use crate::host::watch::GitWatchSubscription;

use super::catalog::{BranchRelation, CatalogPage, RepositorySummary};
use super::{GitError, Repository, RepositoryQuery};

#[cfg(any(feature = "ui", test))]
pub(crate) struct RequestPath<'a> {
    display: &'a str,
    bytes: &'a [u8],
}

#[cfg(any(feature = "ui", test))]
impl<'a> RequestPath<'a> {
    pub(crate) fn new(display: &'a str, bytes: &'a [u8]) -> Self {
        Self { display, bytes }
    }

    pub(crate) fn resolve(&self, repo_root: &Path) -> PathBuf {
        if self.bytes.is_empty() {
            return PathBuf::from(self.display);
        }
        repo_root.join(GitCommand::path_from_bytes(self.bytes))
    }
}

impl TryFrom<(&Path, usize, usize)> for CatalogPage<CommitEntry> {
    type Error = GitError;

    fn try_from((root, offset, limit): (&Path, usize, usize)) -> Result<Self, Self::Error> {
        let (_, _, has_head) = GitCommand::read(root, &["rev-parse", "--verify", "HEAD"])?;
        if !has_head {
            return Ok(Self {
                entries: Vec::new(),
                #[cfg(feature = "ui")]
                has_more: false,
            });
        }
        let skip = format!("--skip={offset}");
        let count = format!("-{}", limit.saturating_add(1));
        let (stdout, stderr, ok) = GitCommand::read(
            root,
            &[
                "log",
                &skip,
                &count,
                "--date=short",
                "--format=%H%x00%h%x00%an%x00%ad%x00%s",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let mut commits = Vec::new();
        for line in stdout.lines() {
            let fields = line.split('\0').collect::<Vec<_>>();
            if fields.len() != 5 {
                continue;
            }
            commits.push(CommitEntry {
                sha: fields[0].to_string(),
                short_sha: fields[1].to_string(),
                author: fields[2].to_string(),
                date: fields[3].to_string(),
                summary: fields[4].to_string(),
                body: String::new(),
                references: String::new(),
            });
        }
        #[cfg(feature = "ui")]
        let has_more = commits.len() > limit;
        commits.truncate(limit);
        Ok(Self {
            entries: commits,
            #[cfg(feature = "ui")]
            has_more,
        })
    }
}

pub(super) struct RemoteBranches(pub(super) Vec<BranchEntry>);

impl TryFrom<&Path> for RemoteBranches {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let (_, _, has_head) = GitCommand::read(root, &["rev-parse", "--verify", "HEAD"])?;
        let format = if has_head {
            "--format=%(refname:short)%00%(symref)%00%(objectname:short)%00%(ahead-behind:HEAD)"
        } else {
            "--format=%(refname:short)%00%(symref)%00%(objectname:short)%00"
        };
        let (stdout, stderr, ok) = GitCommand::read(
            root,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                format,
                "refs/remotes",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let mut branches = Vec::new();
        for line in stdout.lines() {
            let fields = line.split('\0').collect::<Vec<_>>();
            if fields.len() != 4 || !fields[1].is_empty() {
                continue;
            }
            let BranchRelation(ahead, behind) = BranchRelation::from(fields[3]);
            branches.push(BranchEntry {
                name: fields[0].to_string(),
                current: false,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: fields[2].to_string(),
                ahead,
                behind,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            });
        }
        Ok(Self(branches))
    }
}

pub(super) struct RepositoryTags(pub(super) Vec<TagEntry>);

impl TryFrom<&Path> for RepositoryTags {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = GitCommand::read(
            root,
            &[
                "for-each-ref",
                "--sort=-creatordate",
                "--format=%(refname:short)%00%(objectname:short)%00%(creatordate:relative)%00%(subject)",
                "refs/tags",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let mut tags = Vec::new();
        for line in stdout.lines() {
            let fields = line.splitn(4, '\0').collect::<Vec<_>>();
            if fields.len() != 4 {
                continue;
            }
            tags.push(TagEntry {
                name: fields[0].to_string(),
                short_sha: fields[1].to_string(),
                date: fields[2].to_string(),
                message: fields[3].to_string(),
            });
        }
        Ok(Self(tags))
    }
}

pub(super) struct RepositoryStashes(pub(super) Vec<StashEntry>);

impl TryFrom<&Path> for RepositoryStashes {
    type Error = GitError;

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) =
            GitCommand::read(root, &["stash", "list", "--format=%gd%x00%gs"])?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let mut entries = Vec::new();
        for line in stdout.lines() {
            let Some((reference, message)) = line.split_once('\0') else {
                continue;
            };
            let index = reference
                .strip_prefix("stash@{")
                .and_then(|value| value.strip_suffix('}'))
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(entries.len() as u32);
            entries.push(StashEntry {
                index,
                reference: reference.to_string(),
                message: message.to_string(),
            });
        }
        Ok(Self(entries))
    }
}

#[derive(Clone, Copy)]
pub struct RepositorySnapshot<'a>(pub &'a Path);

impl RepositorySnapshot<'_> {
    pub fn summary(self) -> Result<SnapshotData, GitError> {
        Ok(self.load_summary()?.snapshot)
    }

    pub fn load(self) -> Result<SnapshotData, GitError> {
        let mut snapshot = self.load_summary()?.snapshot;
        let root = Path::new(&snapshot.repo_root);
        snapshot.commits = CatalogPage::<CommitEntry>::try_from((root, 0, 50))?.entries;
        snapshot.branches =
            CatalogPage::<BranchEntry>::try_from((root, snapshot.branch.as_str()))?.entries;
        snapshot.remote_branches = RemoteBranches::try_from(root)?.0;
        snapshot.tags = RepositoryTags::try_from(root)?.0;
        snapshot.stashes = RepositoryStashes::try_from(root)?.0;
        Ok(snapshot)
    }

    pub(crate) fn load_summary(self) -> Result<RepositorySummary, GitError> {
        let (repository, is_worktree) = RepositoryQuery(self.0).discover_with_worktree()?;
        self.load_discovered_summary(&repository, is_worktree)
    }

    pub(crate) fn load_discovered_summary(
        self,
        repository: &Repository,
        is_worktree: bool,
    ) -> Result<RepositorySummary, GitError> {
        let repo_root = repository.0.as_path();
        let args = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ];
        let (stdout, stderr, ok) = GitCommand::read_bytes(repo_root, &args)?;
        if !ok {
            return Err(GitCommand::error(
                &String::from_utf8_lossy(&stdout),
                &stderr,
            ));
        }
        let parsed = parse::ParsedStatuses::parse(&stdout);
        let branch = parsed.branch.clone();
        let upstream = parsed.upstream.clone();
        let ahead = parsed.ahead;
        let behind = parsed.behind;
        let mut files: Vec<_> = parsed.into();
        files.sort_by(|left, right| left.path_bytes.cmp(&right.path_bytes));
        let repo_name = RepoInfo::name_at(repo_root);
        let base_ref = BaseRef::resolve(repo_root)
            .map(|reference| reference.branch().to_string())
            .unwrap_or_default();
        #[cfg(feature = "ui")]
        let watch = GitWatchSubscription::read(repo_root)?;
        Ok(RepositorySummary {
            snapshot: SnapshotData {
                path: self.0.to_string_lossy().into_owned(),
                repo_root: repo_root.to_string_lossy().to_string(),
                repo_name,
                is_worktree,
                branch,
                base_ref,
                upstream,
                ahead,
                behind,
                files,
                commits: Vec::new(),
                branches: Vec::new(),
                remote_branches: Vec::new(),
                tags: Vec::new(),
                stashes: Vec::new(),
            },
            #[cfg(feature = "ui")]
            watch,
        })
    }
}
