use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::host::repository::GitCatalogPage;
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{GitCatalogEntries, GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::{CatalogFetchTask, CatalogSet, CatalogSlot, CatalogSyncState};

pub(super) struct CatalogCollectPlugin;

impl Plugin for CatalogCollectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, poll_pages.in_set(CatalogSet::Collect));
    }
}

struct UnpackedCatalogPage(GitCatalogEntries, bool);

impl From<GitCatalogPage> for UnpackedCatalogPage {
    fn from(page: GitCatalogPage) -> Self {
        match page {
            GitCatalogPage::LocalBranches(entries, has_more) => {
                Self(GitCatalogEntries::LocalBranches(entries), has_more)
            }
            GitCatalogPage::RemoteBranches(entries, has_more) => {
                Self(GitCatalogEntries::RemoteBranches(entries), has_more)
            }
            GitCatalogPage::Tags(entries, has_more) => {
                Self(GitCatalogEntries::Tags(entries), has_more)
            }
            GitCatalogPage::Commits(entries, has_more) => {
                Self(GitCatalogEntries::Commits(entries), has_more)
            }
            GitCatalogPage::Stashes(entries, has_more) => {
                Self(GitCatalogEntries::Stashes(entries), has_more)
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
                let progress = GitCatalogProgress {
                    initialized: true,
                    loaded: true,
                    loading: false,
                    has_more,
                    failed: false,
                };
                let clear_msg = current.failed && !state.snapshot.has_failed_catalog();
                (Some(entries), progress, clear_msg.then(String::new))
            }
            Ok(Err(error)) => {
                let progress = GitCatalogProgress {
                    initialized: current.initialized,
                    loaded: current.loaded,
                    loading: false,
                    has_more: current.has_more,
                    failed: true,
                };
                (None, progress, Some(error))
            }
            Err(_) => {
                let progress = GitCatalogProgress {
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
        let patch = GitCatalogPatch {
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
        if !progress.failed && !state.snapshot.has_failed_catalog() && current.failed {
            state.bypass_change_detection().snapshot.message.clear();
        }
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
            fetch.page, &patch,
        ));
    }
}
