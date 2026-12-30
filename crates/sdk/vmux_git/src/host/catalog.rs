use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use crate::event::GitCatalog;
use crate::host::repository::GitCatalogPage;
use crate::host::runtime::{GitTask, Runtime};
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{
    CatalogEntries, CatalogPatch, CatalogProgress, PageControllerState, Panel, RepositoryUiState,
};

use requests::CatalogRequestsPlugin;
use sync::CatalogSyncPlugin;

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
    panel: Panel,
    branch_collection: crate::state::BranchCollection,
    selected_commit: String,
}

impl From<&PageControllerState> for CatalogContext {
    fn from(controller: &PageControllerState) -> Self {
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
        app.init_resource::<Runtime>()
            .configure_sets(
                Update,
                (CatalogSet::Collect, CatalogSet::Sync)
                    .chain()
                    .in_set(crate::host::GitUpdateSet::Catalog),
            )
            .add_plugins((CatalogRequestsPlugin, CatalogSyncPlugin))
            .add_systems(Update, poll_pages.in_set(CatalogSet::Collect));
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
            .resource::<Runtime>()
            .interactive
            .try_spawn(wake, move || {
                #[cfg(test)]
                if let Some(loader) = loader {
                    return loader(&repo_root, catalog, &branch, offset, CATALOG_PAGE_SIZE);
                }
                GitCatalogPage::try_from((
                    repo_root.as_path(),
                    catalog,
                    branch.as_str(),
                    offset,
                    CATALOG_PAGE_SIZE,
                ))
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

struct UnpackedCatalogPage(CatalogEntries, bool);

impl From<GitCatalogPage> for UnpackedCatalogPage {
    fn from(page: GitCatalogPage) -> Self {
        match page {
            GitCatalogPage::LocalBranches(entries, has_more) => {
                Self(CatalogEntries::LocalBranches(entries), has_more)
            }
            GitCatalogPage::RemoteBranches(entries, has_more) => {
                Self(CatalogEntries::RemoteBranches(entries), has_more)
            }
            GitCatalogPage::Tags(entries, has_more) => {
                Self(CatalogEntries::Tags(entries), has_more)
            }
            GitCatalogPage::Commits(entries, has_more) => {
                Self(CatalogEntries::Commits(entries), has_more)
            }
            GitCatalogPage::Stashes(entries, has_more) => {
                Self(CatalogEntries::Stashes(entries), has_more)
            }
        }
    }
}

fn poll_pages(
    mut tasks: Query<(Entity, &mut CatalogFetchTask)>,
    mut pages: Query<(
        &mut GitState,
        &mut GitCatalogRevision,
        &mut CatalogSyncState,
    )>,
    mut commands: Commands,
) {
    for (task_entity, mut fetch) in &mut tasks {
        let Some(result) = fetch.task.poll() else {
            continue;
        };
        commands.entity(task_entity).despawn();
        let Ok((mut state, mut revision, mut sync_state)) = pages.get_mut(fetch.page) else {
            continue;
        };
        let slot = CatalogSlot::from(fetch.catalog).0;
        if !sync_state.active[slot]
            || sync_state.epochs[slot] != fetch.epoch
            || state.snapshot.repository.is_none()
        {
            continue;
        }
        let current = state.snapshot.catalog(fetch.catalog);
        let (entries, progress, message) = match result {
            Ok(Ok(page)) => {
                let UnpackedCatalogPage(entries, has_more) = UnpackedCatalogPage::from(page);
                let progress = CatalogProgress {
                    initialized: true,
                    loaded: true,
                    loading: false,
                    has_more,
                    failed: false,
                };
                let has_failed = ALL_CATALOGS
                    .iter()
                    .any(|&catalog| state.snapshot[catalog].failed);
                let clear_msg = current.failed && !has_failed;
                (Some(entries), progress, clear_msg.then(String::new))
            }
            Ok(Err(error)) => {
                let progress = CatalogProgress {
                    initialized: current.initialized,
                    loaded: current.loaded,
                    loading: false,
                    has_more: current.has_more,
                    failed: true,
                };
                (None, progress, Some(error))
            }
            Err(_) => {
                let progress = CatalogProgress {
                    initialized: current.initialized,
                    loaded: current.loaded,
                    loading: false,
                    has_more: current.has_more,
                    failed: true,
                };
                (None, progress, Some("catalog task canceled".to_string()))
            }
        };
        sync_state.loading[slot] = progress.loading;
        sync_state.has_more[slot] = progress.has_more;
        sync_state.failed[slot] = progress.failed;
        sync_state.initialized[slot] = true;
        let patch = CatalogPatch {
            catalog: fetch.catalog,
            offset: u32::try_from(fetch.offset).unwrap_or(u32::MAX),
            entries,
            progress,
            message,
        };
        state
            .bypass_change_detection()
            .snapshot
            .apply_catalog_patch(&patch);
        let has_failed = ALL_CATALOGS
            .iter()
            .any(|&catalog| state.snapshot[catalog].failed);
        if !progress.failed && !has_failed && current.failed {
            state.bypass_change_detection().snapshot.message.clear();
        }
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
            fetch.page, &patch,
        ));
    }
}
