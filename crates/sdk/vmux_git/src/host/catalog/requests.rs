use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{UiEvent, UiPlugin};
use vmux_query::{FetchNextPage, InfiniteQuerySubscription, RetryInfinitePage};

use crate::event::{GitCatalog, GitCatalogNextRequest, GitCatalogRetryRequest};
use crate::host::state::GitState;
use crate::state::{GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::{
    CatalogSlot, CatalogSyncState, CommitsCatalog, GitCatalogKey, LocalBranchesCatalog,
    RemoteBranchesCatalog, StashesCatalog, TagsCatalog,
};

pub(super) struct CatalogRequestsPlugin;

impl Plugin for CatalogRequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitCatalogNextRequest,
            GitCatalogRetryRequest,
        )>())
        .add_observer(load_next)
        .add_observer(retry);
    }
}

#[derive(SystemParam)]
pub(super) struct CatalogNextWriters<'w> {
    local: MessageWriter<'w, FetchNextPage<LocalBranchesCatalog, GitCatalogKey>>,
    remote: MessageWriter<'w, FetchNextPage<RemoteBranchesCatalog, GitCatalogKey>>,
    tags: MessageWriter<'w, FetchNextPage<TagsCatalog, GitCatalogKey>>,
    commits: MessageWriter<'w, FetchNextPage<CommitsCatalog, GitCatalogKey>>,
    stashes: MessageWriter<'w, FetchNextPage<StashesCatalog, GitCatalogKey>>,
}

impl CatalogNextWriters<'_> {
    pub(super) fn write(&mut self, catalog: GitCatalog, key: GitCatalogKey) {
        match catalog {
            GitCatalog::LocalBranches => {
                self.local.write(FetchNextPage::from(key));
            }
            GitCatalog::RemoteBranches => {
                self.remote.write(FetchNextPage::from(key));
            }
            GitCatalog::Tags => {
                self.tags.write(FetchNextPage::from(key));
            }
            GitCatalog::Commits => {
                self.commits.write(FetchNextPage::from(key));
            }
            GitCatalog::Stashes => {
                self.stashes.write(FetchNextPage::from(key));
            }
        }
    }
}

#[derive(SystemParam)]
pub(super) struct CatalogRetryWriters<'w> {
    local: MessageWriter<'w, RetryInfinitePage<LocalBranchesCatalog, GitCatalogKey>>,
    remote: MessageWriter<'w, RetryInfinitePage<RemoteBranchesCatalog, GitCatalogKey>>,
    tags: MessageWriter<'w, RetryInfinitePage<TagsCatalog, GitCatalogKey>>,
    commits: MessageWriter<'w, RetryInfinitePage<CommitsCatalog, GitCatalogKey>>,
    stashes: MessageWriter<'w, RetryInfinitePage<StashesCatalog, GitCatalogKey>>,
}

impl CatalogRetryWriters<'_> {
    pub(super) fn write(&mut self, catalog: GitCatalog, key: GitCatalogKey) {
        match catalog {
            GitCatalog::LocalBranches => {
                self.local.write(RetryInfinitePage::from(key));
            }
            GitCatalog::RemoteBranches => {
                self.remote.write(RetryInfinitePage::from(key));
            }
            GitCatalog::Tags => {
                self.tags.write(RetryInfinitePage::from(key));
            }
            GitCatalog::Commits => {
                self.commits.write(RetryInfinitePage::from(key));
            }
            GitCatalog::Stashes => {
                self.stashes.write(RetryInfinitePage::from(key));
            }
        }
    }
}

type CatalogSubRow<'a> = (
    &'a mut GitState,
    &'a mut CatalogSyncState,
    Option<&'a InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>>,
    Option<&'a InfiniteQuerySubscription<RemoteBranchesCatalog, GitCatalogKey>>,
    Option<&'a InfiniteQuerySubscription<TagsCatalog, GitCatalogKey>>,
    Option<&'a InfiniteQuerySubscription<CommitsCatalog, GitCatalogKey>>,
    Option<&'a InfiniteQuerySubscription<StashesCatalog, GitCatalogKey>>,
);

fn load_next(
    trigger: On<UiEvent<GitCatalogNextRequest>>,
    mut pages: Query<CatalogSubRow>,
    mut next_writers: CatalogNextWriters,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok((mut state, mut sync_state, local, remote, tags, commits, stashes)) =
        pages.get_mut(webview)
    else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    if !progress.loaded || progress.loading || !progress.has_more {
        return;
    }
    let key = match catalog {
        GitCatalog::LocalBranches => local.map(|sub| sub.key.clone()),
        GitCatalog::RemoteBranches => remote.map(|sub| sub.key.clone()),
        GitCatalog::Tags => tags.map(|sub| sub.key.clone()),
        GitCatalog::Commits => commits.map(|sub| sub.key.clone()),
        GitCatalog::Stashes => stashes.map(|sub| sub.key.clone()),
    };
    let Some(key) = key else {
        return;
    };
    let next_progress = GitCatalogProgress {
        loading: true,
        failed: false,
        ..progress
    };
    *state
        .bypass_change_detection()
        .snapshot
        .catalog_mut(catalog) = next_progress;
    let slot = CatalogSlot::from(catalog).0;
    sync_state.loading[slot] = true;
    sync_state.failed[slot] = false;
    let offset = state
        .snapshot
        .repository
        .as_ref()
        .map_or(0, |repo| repo.catalog_len(catalog));
    let patch = GitCatalogPatch {
        catalog,
        offset: u32::try_from(offset).unwrap_or(u32::MAX),
        entries: None,
        progress: next_progress,
        message: None,
    };
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        webview, &patch,
    ));
    next_writers.write(catalog, key);
}

fn retry(
    trigger: On<UiEvent<GitCatalogRetryRequest>>,
    mut pages: Query<CatalogSubRow>,
    mut retry_writers: CatalogRetryWriters,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok((mut state, mut sync_state, local, remote, tags, commits, stashes)) =
        pages.get_mut(webview)
    else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    if !progress.failed || progress.loading {
        return;
    }
    let key = match catalog {
        GitCatalog::LocalBranches => local.map(|sub| sub.key.clone()),
        GitCatalog::RemoteBranches => remote.map(|sub| sub.key.clone()),
        GitCatalog::Tags => tags.map(|sub| sub.key.clone()),
        GitCatalog::Commits => commits.map(|sub| sub.key.clone()),
        GitCatalog::Stashes => stashes.map(|sub| sub.key.clone()),
    };
    let Some(key) = key else {
        return;
    };
    let next_progress = GitCatalogProgress {
        loading: true,
        failed: false,
        ..progress
    };
    *state
        .bypass_change_detection()
        .snapshot
        .catalog_mut(catalog) = next_progress;
    let clear_message = !state.snapshot.has_failed_catalog();
    if clear_message {
        state.bypass_change_detection().snapshot.message.clear();
    }
    let slot = CatalogSlot::from(catalog).0;
    sync_state.loading[slot] = true;
    sync_state.failed[slot] = false;
    let patch = GitCatalogPatch {
        catalog,
        offset: 0,
        entries: None,
        progress: next_progress,
        message: clear_message.then(String::new),
    };
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        webview, &patch,
    ));
    retry_writers.write(catalog, key);
}
