use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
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
    mut local_next: MessageWriter<FetchNextPage<LocalBranchesCatalog, GitCatalogKey>>,
    mut remote_next: MessageWriter<FetchNextPage<RemoteBranchesCatalog, GitCatalogKey>>,
    mut tags_next: MessageWriter<FetchNextPage<TagsCatalog, GitCatalogKey>>,
    mut commits_next: MessageWriter<FetchNextPage<CommitsCatalog, GitCatalogKey>>,
    mut stashes_next: MessageWriter<FetchNextPage<StashesCatalog, GitCatalogKey>>,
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
    match catalog {
        GitCatalog::LocalBranches => {
            local_next.write(FetchNextPage::from(key));
        }
        GitCatalog::RemoteBranches => {
            remote_next.write(FetchNextPage::from(key));
        }
        GitCatalog::Tags => {
            tags_next.write(FetchNextPage::from(key));
        }
        GitCatalog::Commits => {
            commits_next.write(FetchNextPage::from(key));
        }
        GitCatalog::Stashes => {
            stashes_next.write(FetchNextPage::from(key));
        }
    }
}

fn retry(
    trigger: On<UiEvent<GitCatalogRetryRequest>>,
    mut pages: Query<CatalogSubRow>,
    mut local_retry: MessageWriter<RetryInfinitePage<LocalBranchesCatalog, GitCatalogKey>>,
    mut remote_retry: MessageWriter<RetryInfinitePage<RemoteBranchesCatalog, GitCatalogKey>>,
    mut tags_retry: MessageWriter<RetryInfinitePage<TagsCatalog, GitCatalogKey>>,
    mut commits_retry: MessageWriter<RetryInfinitePage<CommitsCatalog, GitCatalogKey>>,
    mut stashes_retry: MessageWriter<RetryInfinitePage<StashesCatalog, GitCatalogKey>>,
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
    match catalog {
        GitCatalog::LocalBranches => {
            local_retry.write(RetryInfinitePage::from(key));
        }
        GitCatalog::RemoteBranches => {
            remote_retry.write(RetryInfinitePage::from(key));
        }
        GitCatalog::Tags => {
            tags_retry.write(RetryInfinitePage::from(key));
        }
        GitCatalog::Commits => {
            commits_retry.write(RetryInfinitePage::from(key));
        }
        GitCatalog::Stashes => {
            stashes_retry.write(RetryInfinitePage::from(key));
        }
    }
}
