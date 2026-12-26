use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_git::GitCatalogPage;
use vmux_git::event::{GitBranchEntry, GitCatalog, GitCommitEntry, GitStashEntry, GitTagEntry};
use vmux_git::state::{GitBranchCollection, GitPageControllerState, GitPanel};
use vmux_job::Lane;
use vmux_query::{
    InfinitePageOutput, InfiniteQueryPlugin, InfiniteQuerySubscription, QueryPolicy,
    QueryRuntimePlugin,
};

use project::CatalogProjectionPlugin;
use requests::CatalogRequestsPlugin;
use sync::CatalogSyncPlugin;

mod project;
mod requests;
mod sync;

#[cfg(test)]
mod tests;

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

pub(super) struct CatalogPlugin;

pub(super) struct LocalBranchesCatalog;

pub(super) struct RemoteBranchesCatalog;

pub(super) struct TagsCatalog;

pub(super) struct CommitsCatalog;

pub(super) struct StashesCatalog;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct GitCatalogKey {
    pub(super) repo_root: PathBuf,
    pub(super) current_branch: String,
    pub(super) epoch: u64,
}

#[derive(Component, Clone, PartialEq, Eq)]
pub(super) struct CatalogContext {
    panel: GitPanel,
    branch_collection: GitBranchCollection,
    selected_commit: String,
}

impl From<&GitPageControllerState> for CatalogContext {
    fn from(controller: &GitPageControllerState) -> Self {
        Self {
            panel: controller.focused_panel,
            branch_collection: controller.branch_collection,
            selected_commit: controller.selected_commit.clone(),
        }
    }
}

#[derive(Component, Default)]
pub(in crate::host) struct CatalogSyncState {
    pub(super) repo_root: String,
    pub(super) branch: String,
    pub(super) epochs: [u64; 5],
    pub(super) revisions: [u64; 5],
    pub(super) loading: [bool; 5],
    pub(super) has_more: [bool; 5],
    pub(super) failed: [bool; 5],
    pub(super) initialized: [bool; 5],
}

pub(super) struct CatalogSlot(pub(super) usize);

impl From<GitCatalog> for CatalogSlot {
    fn from(catalog: GitCatalog) -> Self {
        Self(match catalog {
            GitCatalog::LocalBranches => 0,
            GitCatalog::RemoteBranches => 1,
            GitCatalog::Tags => 2,
            GitCatalog::Commits => 3,
            GitCatalog::Stashes => 4,
        })
    }
}

pub(in crate::host) type CatalogPageCleanup = (
    CatalogSyncState,
    CatalogContext,
    InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>,
    InfiniteQuerySubscription<RemoteBranchesCatalog, GitCatalogKey>,
    InfiniteQuerySubscription<TagsCatalog, GitCatalogKey>,
    InfiniteQuerySubscription<CommitsCatalog, GitCatalogKey>,
    InfiniteQuerySubscription<StashesCatalog, GitCatalogKey>,
);

impl GitCatalogKey {
    fn load_page<T>(
        self,
        cursor: Option<usize>,
        catalog: GitCatalog,
        extract: fn(GitCatalogPage) -> Option<(Vec<T>, bool)>,
    ) -> Result<InfinitePageOutput<Vec<T>, usize>, String> {
        let offset = cursor.unwrap_or(0);
        let page = GitCatalogPage::load(
            &self.repo_root,
            catalog,
            &self.current_branch,
            offset,
            CATALOG_PAGE_SIZE,
        )
        .map_err(|error| error.0)?;
        let Some((entries, has_more)) = extract(page) else {
            return Err("unexpected catalog page".to_string());
        };
        Ok(InfinitePageOutput {
            next_cursor: has_more.then_some(offset.saturating_add(entries.len())),
            prev_cursor: (offset > 0).then_some(offset.saturating_sub(CATALOG_PAGE_SIZE)),
            page: entries,
            total_hint: None,
        })
    }
}

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            QueryRuntimePlugin,
            InfiniteQueryPlugin::<
                LocalBranchesCatalog,
                GitCatalogKey,
                usize,
                Vec<GitBranchEntry>,
            >::new(|key, cursor| {
                key.load_page(cursor, GitCatalog::LocalBranches, |page| match page {
                    GitCatalogPage::LocalBranches(entries, has_more) => Some((entries, has_more)),
                    _ => None,
                })
            })
            .with_policy(CATALOG_POLICY),
            InfiniteQueryPlugin::<
                RemoteBranchesCatalog,
                GitCatalogKey,
                usize,
                Vec<GitBranchEntry>,
            >::new(|key, cursor| {
                key.load_page(cursor, GitCatalog::RemoteBranches, |page| match page {
                    GitCatalogPage::RemoteBranches(entries, has_more) => Some((entries, has_more)),
                    _ => None,
                })
            })
            .with_policy(CATALOG_POLICY),
            InfiniteQueryPlugin::<TagsCatalog, GitCatalogKey, usize, Vec<GitTagEntry>>::new(
                |key, cursor| {
                    key.load_page(cursor, GitCatalog::Tags, |page| match page {
                        GitCatalogPage::Tags(entries, has_more) => Some((entries, has_more)),
                        _ => None,
                    })
                },
            )
            .with_policy(CATALOG_POLICY),
            InfiniteQueryPlugin::<CommitsCatalog, GitCatalogKey, usize, Vec<GitCommitEntry>>::new(
                |key, cursor| {
                    key.load_page(cursor, GitCatalog::Commits, |page| match page {
                        GitCatalogPage::Commits(entries, has_more) => Some((entries, has_more)),
                        _ => None,
                    })
                },
            )
            .with_policy(CATALOG_POLICY),
            InfiniteQueryPlugin::<StashesCatalog, GitCatalogKey, usize, Vec<GitStashEntry>>::new(
                |key, cursor| {
                    key.load_page(cursor, GitCatalog::Stashes, |page| match page {
                        GitCatalogPage::Stashes(entries, has_more) => Some((entries, has_more)),
                        _ => None,
                    })
                },
            )
            .with_policy(CATALOG_POLICY),
            CatalogRequestsPlugin,
            CatalogSyncPlugin,
            CatalogProjectionPlugin,
        ));
    }
}
