use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{GitCatalogNextRequest, GitCatalogRetryRequest};
use crate::host::state::GitState;
use crate::state::{GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::{CatalogSlot, CatalogSyncState, SpawnCatalogFetch};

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

fn load_next(
    trigger: On<UiEvent<GitCatalogNextRequest>>,
    mut pages: Query<(&mut GitState, &mut CatalogSyncState)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok((mut state, mut sync_state)) = pages.get_mut(webview) else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    let slot = CatalogSlot::from(catalog).0;
    if !progress.loaded || progress.loading || !progress.has_more || !sync_state.active[slot] {
        return;
    }
    let Some((repo_root, branch)) = state
        .snapshot
        .repository
        .as_ref()
        .map(|repo| (PathBuf::from(&repo.repo_root), repo.branch.clone()))
    else {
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
    commands.queue(SpawnCatalogFetch {
        page: webview,
        catalog,
        repo_root,
        branch,
        epoch: sync_state.epochs[slot],
        offset,
    });
}

fn retry(
    trigger: On<UiEvent<GitCatalogRetryRequest>>,
    mut pages: Query<(&mut GitState, &mut CatalogSyncState)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok((mut state, mut sync_state)) = pages.get_mut(webview) else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    let slot = CatalogSlot::from(catalog).0;
    if !progress.failed || progress.loading || !sync_state.active[slot] {
        return;
    }
    let Some((repo_root, branch)) = state
        .snapshot
        .repository
        .as_ref()
        .map(|repo| (PathBuf::from(&repo.repo_root), repo.branch.clone()))
    else {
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
        message: clear_message.then(String::new),
    };
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        webview, &patch,
    ));
    commands.queue(SpawnCatalogFetch {
        page: webview,
        catalog,
        repo_root,
        branch,
        epoch: sync_state.epochs[slot],
        offset,
    });
}
