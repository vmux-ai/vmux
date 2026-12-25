use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_query::{InfiniteQueryPlugin, InfiniteQuerySubscription, QueryRuntimePlugin};

use crate::event::{GitBranchEntry, GitCatalog, GitCommitEntry, GitStashEntry, GitTagEntry};
use crate::state::{GitBranchCollection, GitPageControllerState, GitPanel};

use fetch::{CommitsPage, LocalBranchesPage, RemoteBranchesPage, StashesPage, TagsPage};
use project::CatalogProjectionPlugin;
use requests::CatalogRequestsPlugin;
use sync::CatalogSyncPlugin;

mod fetch;
mod project;
mod requests;
mod sync;

#[cfg(test)]
mod tests;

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

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            QueryRuntimePlugin,
            InfiniteQueryPlugin::<
                LocalBranchesCatalog,
                GitCatalogKey,
                usize,
                Vec<GitBranchEntry>,
            >::new(|key, cursor| LocalBranchesPage::try_from((key, cursor)).map(|page| page.0))
            .with_policy(fetch::CATALOG_POLICY),
            InfiniteQueryPlugin::<
                RemoteBranchesCatalog,
                GitCatalogKey,
                usize,
                Vec<GitBranchEntry>,
            >::new(|key, cursor| RemoteBranchesPage::try_from((key, cursor)).map(|page| page.0))
            .with_policy(fetch::CATALOG_POLICY),
            InfiniteQueryPlugin::<TagsCatalog, GitCatalogKey, usize, Vec<GitTagEntry>>::new(
                |key, cursor| TagsPage::try_from((key, cursor)).map(|page| page.0),
            )
            .with_policy(fetch::CATALOG_POLICY),
            InfiniteQueryPlugin::<CommitsCatalog, GitCatalogKey, usize, Vec<GitCommitEntry>>::new(
                |key, cursor| CommitsPage::try_from((key, cursor)).map(|page| page.0),
            )
            .with_policy(fetch::CATALOG_POLICY),
            InfiniteQueryPlugin::<StashesCatalog, GitCatalogKey, usize, Vec<GitStashEntry>>::new(
                |key, cursor| StashesPage::try_from((key, cursor)).map(|page| page.0),
            )
            .with_policy(fetch::CATALOG_POLICY),
            CatalogRequestsPlugin,
            CatalogSyncPlugin,
            CatalogProjectionPlugin,
        ));
    }
}
