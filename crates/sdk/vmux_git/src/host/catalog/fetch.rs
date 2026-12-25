use vmux_job::Lane;
use vmux_query::{InfinitePageOutput, QueryPolicy};

use crate::event::{GitBranchEntry, GitCatalog, GitCommitEntry, GitStashEntry, GitTagEntry};
use crate::host::repository::GitCatalogPage;

use super::GitCatalogKey;

pub(super) const CATALOG_PAGE_SIZE: usize = 40;
pub(super) const COMMIT_MAX_PAGES: usize = 256;

pub(super) const CATALOG_POLICY: QueryPolicy = QueryPolicy {
    stale_ms: 86_400_000,
    gc_ms: 300_000,
    retry_max: 0,
    retry_base_ms: 500,
    retry_max_ms: 15_000,
    lane: Lane::Short,
};

struct PageCursor {
    offset: usize,
    has_more: bool,
}

struct LoadedPage<T>(InfinitePageOutput<Vec<T>, usize>);

impl<T> From<(Vec<T>, PageCursor)> for LoadedPage<T> {
    fn from((entries, cursor): (Vec<T>, PageCursor)) -> Self {
        let next_cursor = cursor
            .has_more
            .then_some(cursor.offset.saturating_add(entries.len()));
        let prev_cursor =
            (cursor.offset > 0).then_some(cursor.offset.saturating_sub(CATALOG_PAGE_SIZE));
        Self(InfinitePageOutput {
            page: entries,
            next_cursor,
            prev_cursor,
            total_hint: None,
        })
    }
}

pub(super) struct LocalBranchesPage(pub(super) InfinitePageOutput<Vec<GitBranchEntry>, usize>);

impl TryFrom<(GitCatalogKey, Option<usize>)> for LocalBranchesPage {
    type Error = String;

    fn try_from((key, cursor): (GitCatalogKey, Option<usize>)) -> Result<Self, Self::Error> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &key.repo_root,
            GitCatalog::LocalBranches,
            &key.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        match page {
            GitCatalogPage::LocalBranches(entries, has_more) => Ok(Self(
                LoadedPage::from((entries, PageCursor { offset, has_more })).0,
            )),
            _ => Err("unexpected local branches page".to_string()),
        }
    }
}

pub(super) struct RemoteBranchesPage(pub(super) InfinitePageOutput<Vec<GitBranchEntry>, usize>);

impl TryFrom<(GitCatalogKey, Option<usize>)> for RemoteBranchesPage {
    type Error = String;

    fn try_from((key, cursor): (GitCatalogKey, Option<usize>)) -> Result<Self, Self::Error> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &key.repo_root,
            GitCatalog::RemoteBranches,
            &key.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        match page {
            GitCatalogPage::RemoteBranches(entries, has_more) => Ok(Self(
                LoadedPage::from((entries, PageCursor { offset, has_more })).0,
            )),
            _ => Err("unexpected remote branches page".to_string()),
        }
    }
}

pub(super) struct TagsPage(pub(super) InfinitePageOutput<Vec<GitTagEntry>, usize>);

impl TryFrom<(GitCatalogKey, Option<usize>)> for TagsPage {
    type Error = String;

    fn try_from((key, cursor): (GitCatalogKey, Option<usize>)) -> Result<Self, Self::Error> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &key.repo_root,
            GitCatalog::Tags,
            &key.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        match page {
            GitCatalogPage::Tags(entries, has_more) => Ok(Self(
                LoadedPage::from((entries, PageCursor { offset, has_more })).0,
            )),
            _ => Err("unexpected tags page".to_string()),
        }
    }
}

pub(super) struct CommitsPage(pub(super) InfinitePageOutput<Vec<GitCommitEntry>, usize>);

impl TryFrom<(GitCatalogKey, Option<usize>)> for CommitsPage {
    type Error = String;

    fn try_from((key, cursor): (GitCatalogKey, Option<usize>)) -> Result<Self, Self::Error> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &key.repo_root,
            GitCatalog::Commits,
            &key.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        match page {
            GitCatalogPage::Commits(entries, has_more) => Ok(Self(
                LoadedPage::from((entries, PageCursor { offset, has_more })).0,
            )),
            _ => Err("unexpected commits page".to_string()),
        }
    }
}

pub(super) struct StashesPage(pub(super) InfinitePageOutput<Vec<GitStashEntry>, usize>);

impl TryFrom<(GitCatalogKey, Option<usize>)> for StashesPage {
    type Error = String;

    fn try_from((key, cursor): (GitCatalogKey, Option<usize>)) -> Result<Self, Self::Error> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &key.repo_root,
            GitCatalog::Stashes,
            &key.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        match page {
            GitCatalogPage::Stashes(entries, has_more) => Ok(Self(
                LoadedPage::from((entries, PageCursor { offset, has_more })).0,
            )),
            _ => Err("unexpected stashes page".to_string()),
        }
    }
}
