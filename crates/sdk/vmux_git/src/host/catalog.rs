use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use crate::event::GitCatalog;
use crate::host::repository::GitCatalogPage;
use crate::host::runtime::{GitRuntime, GitTask};
use crate::state::{GitPageControllerState, GitPanel};

use collect::CatalogCollectPlugin;
use requests::CatalogRequestsPlugin;
use sync::CatalogSyncPlugin;

mod collect;
mod requests;
mod sync;

#[cfg(test)]
mod tests;

pub(super) const CATALOG_PAGE_SIZE: usize = 40;
pub(super) const AUTO_COMMIT_LIMIT: usize = 400;

pub(super) const ALL_CATALOGS: [GitCatalog; 5] = [
    GitCatalog::LocalBranches,
    GitCatalog::RemoteBranches,
    GitCatalog::Tags,
    GitCatalog::Commits,
    GitCatalog::Stashes,
];

pub(super) struct CatalogPlugin;

#[derive(Component, Clone, PartialEq, Eq)]
pub(super) struct CatalogContext {
    panel: GitPanel,
    branch_collection: crate::state::GitBranchCollection,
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
    pub(super) loading: [bool; 5],
    pub(super) has_more: [bool; 5],
    pub(super) failed: [bool; 5],
    pub(super) initialized: [bool; 5],
    pub(super) active: [bool; 5],
}

#[derive(Component)]
pub(super) struct CatalogFetchTask {
    pub(super) page: Entity,
    pub(super) catalog: GitCatalog,
    #[cfg(test)]
    pub(super) repo_root: PathBuf,
    pub(super) epoch: u64,
    pub(super) offset: usize,
    pub(super) task: GitTask<Result<GitCatalogPage, String>>,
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

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum CatalogSet {
    Collect,
    Sync,
}

pub(in crate::host) type CatalogPageCleanup = (CatalogSyncState, CatalogContext);

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GitRuntime>()
            .configure_sets(
                Update,
                (CatalogSet::Collect, CatalogSet::Sync)
                    .chain()
                    .in_set(crate::host::GitUpdateSet::Catalog),
            )
            .add_plugins((
                CatalogRequestsPlugin,
                CatalogSyncPlugin,
                CatalogCollectPlugin,
            ));
    }
}

pub(super) struct SpawnCatalogFetch {
    pub(super) page: Entity,
    pub(super) catalog: GitCatalog,
    pub(super) repo_root: PathBuf,
    pub(super) branch: String,
    pub(super) epoch: u64,
    pub(super) offset: usize,
}

impl Command for SpawnCatalogFetch {
    type Out = ();

    fn apply(self, world: &mut World) {
        #[cfg(test)]
        let loader = world
            .query::<&tests::CatalogLoader>()
            .iter(world)
            .next()
            .copied()
            .map(|entry| entry.0);
        let wake = world.get_resource::<JobWake>().map(|wake| wake.0.clone());
        let repo_root = self.repo_root.clone();
        let branch = self.branch;
        let catalog = self.catalog;
        let offset = self.offset;
        let Ok(task) = world
            .resource::<GitRuntime>()
            .interactive
            .try_spawn(wake, move || {
                #[cfg(test)]
                if let Some(loader) = loader {
                    return loader(&repo_root, catalog, &branch, offset, CATALOG_PAGE_SIZE);
                }
                GitCatalogPage::load(&repo_root, catalog, &branch, offset, CATALOG_PAGE_SIZE)
                    .map_err(|error| error.0)
            })
        else {
            return;
        };
        world.spawn(CatalogFetchTask {
            page: self.page,
            catalog,
            #[cfg(test)]
            repo_root: self.repo_root,
            epoch: self.epoch,
            offset,
            task,
        });
    }
}
