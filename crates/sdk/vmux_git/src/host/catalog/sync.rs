use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;

use crate::event::GitCatalog;
use crate::host::controller::CommitObjectId;
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{CatalogPatch, CatalogProgress, PageControllerState, Panel, RepositoryUiState};

use super::{
    ALL_CATALOGS, AUTO_COMMIT_LIMIT, CatalogContext, CatalogFetchTask, CatalogSet, CatalogSlot,
    CatalogSyncState, SpawnCatalogFetch,
};

pub(super) struct CatalogSyncPlugin;

impl Plugin for CatalogSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (retry_focused, ApplyDeferred, update_active, enqueue_missing).chain(),
                (cancel_stale_tasks, autoload_selected_commit)
                    .chain()
                    .after(enqueue_missing),
            )
                .in_set(CatalogSet::Sync),
        );
    }
}

fn retry_focused(
    mut pages: Query<
        (
            Entity,
            &mut GitState,
            Ref<PageControllerState>,
            &mut CatalogSyncState,
            Option<&CatalogContext>,
        ),
        Or<(
            Changed<GitState>,
            Changed<PageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, mut state, controller, mut sync_state, context) in &mut pages {
        let Some((repo_root, branch)) = state
            .snapshot
            .repository
            .as_ref()
            .map(|repo| (PathBuf::from(&repo.repo_root), repo.branch.clone()))
        else {
            continue;
        };
        let next_context = CatalogContext::from(&*controller);
        if context == Some(&next_context) {
            continue;
        }
        let mut catalogs = vec![GitCatalog::LocalBranches];
        match controller.focused_panel {
            Panel::Branches => catalogs.push(controller.branch_collection.into()),
            Panel::Commits => catalogs.push(GitCatalog::Commits),
            Panel::Stash => catalogs.push(GitCatalog::Stashes),
            Panel::Files => {}
        }
        catalogs.dedup();
        let mut patches = Vec::new();
        let mut retried = false;
        for catalog in catalogs {
            let current = state.snapshot[catalog];
            if !current.failed {
                continue;
            }
            let slot = CatalogSlot::from(catalog).0;
            let active = sync_state.active[slot];
            let progress = CatalogProgress {
                initialized: current.initialized,
                loaded: current.loaded,
                loading: active,
                has_more: current.has_more,
                failed: false,
            };
            state.bypass_change_detection().snapshot[catalog] = progress;
            if active {
                sync_state.loading[slot] = true;
                sync_state.failed[slot] = false;
                let offset = state
                    .snapshot
                    .repository
                    .as_ref()
                    .map_or(0, |repo| match catalog {
                        GitCatalog::LocalBranches => repo.branches.len(),
                        GitCatalog::RemoteBranches => repo.remote_branches.len(),
                        GitCatalog::Tags => repo.tags.len(),
                        GitCatalog::Commits => repo.commits.len(),
                        GitCatalog::Stashes => repo.stashes.len(),
                    });
                commands.queue(SpawnCatalogFetch {
                    page: entity,
                    catalog,
                    repo_root: repo_root.clone(),
                    branch: branch.clone(),
                    epoch: sync_state.epochs[slot],
                    offset,
                });
            }
            patches.push(CatalogPatch {
                catalog,
                offset: 0,
                entries: None,
                progress,
                message: None,
            });
            retried = true;
        }
        if retried
            && !ALL_CATALOGS
                .iter()
                .any(|&catalog| state.snapshot[catalog].failed)
        {
            state.bypass_change_detection().snapshot.message.clear();
            if let Some(patch) = patches.last_mut() {
                patch.message = Some(String::new());
            }
        }
        commands.entity(entity).insert(next_context);
        for patch in patches {
            commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                entity, &patch,
            ));
        }
    }
}

fn update_active(
    mut pages: Query<
        (&GitState, Ref<PageControllerState>, &mut CatalogSyncState),
        Or<(
            Changed<GitState>,
            Changed<PageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
) {
    for (state, controller, mut sync_state) in &mut pages {
        let Some((current_branch, repo_root, has_staged)) =
            state.snapshot.repository.as_ref().map(|repository| {
                (
                    repository.branch.clone(),
                    repository.repo_root.clone(),
                    repository.files.iter().any(|entry| entry.staged),
                )
            })
        else {
            sync_state.active = [false; 5];
            continue;
        };
        let branch_files_pending = controller.focused_panel == Panel::Branches
            && !controller.selected_branch.is_empty()
            && state.snapshot.branch_files_error.is_empty()
            && state.snapshot.branch_files_reference != controller.selected_branch;
        if branch_files_pending {
            continue;
        }
        let mut requested = vec![GitCatalog::LocalBranches];
        if !controller.selected_commit.is_empty() || has_staged {
            requested.push(GitCatalog::Commits);
        }
        match controller.focused_panel {
            Panel::Branches => requested.push(controller.branch_collection.into()),
            Panel::Commits => requested.push(GitCatalog::Commits),
            Panel::Stash => requested.push(GitCatalog::Stashes),
            Panel::Files => {}
        }
        requested.dedup();
        if sync_state.repo_root != repo_root || sync_state.branch != current_branch {
            sync_state.repo_root.clear();
            sync_state.repo_root.push_str(&repo_root);
            sync_state.branch.clear();
            sync_state.branch.push_str(&current_branch);
            for index in 0..5 {
                sync_state.epochs[index] = sync_state.epochs[index].wrapping_add(1).max(1);
                sync_state.loading[index] = false;
                sync_state.has_more[index] = false;
                sync_state.failed[index] = false;
                sync_state.initialized[index] = false;
            }
        }
        for catalog in ALL_CATALOGS {
            let slot = CatalogSlot::from(catalog).0;
            if !requested.contains(&catalog) {
                sync_state.active[slot] = false;
                continue;
            }
            let progress = state.snapshot[catalog];
            let refreshed = sync_state.initialized[slot]
                && !progress.loaded
                && !progress.loading
                && !progress.failed;
            if refreshed || sync_state.epochs[slot] == 0 {
                sync_state.epochs[slot] = sync_state.epochs[slot].wrapping_add(1).max(1);
                sync_state.loading[slot] = false;
                sync_state.has_more[slot] = false;
                sync_state.failed[slot] = false;
                sync_state.initialized[slot] = false;
            }
            sync_state.active[slot] = true;
        }
    }
}

fn enqueue_missing(
    mut pages: Query<
        (
            Entity,
            &mut GitState,
            Ref<PageControllerState>,
            &mut CatalogSyncState,
        ),
        Or<(
            Changed<GitState>,
            Changed<PageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, mut state, controller, mut sync_state) in &mut pages {
        let Some((current_branch, repo_root)) = state
            .snapshot
            .repository
            .as_ref()
            .map(|repository| (repository.branch.clone(), repository.repo_root.clone()))
        else {
            continue;
        };
        let branch_files_pending = controller.focused_panel == Panel::Branches
            && !controller.selected_branch.is_empty()
            && state.snapshot.branch_files_error.is_empty()
            && state.snapshot.branch_files_reference != controller.selected_branch;
        if branch_files_pending {
            continue;
        }
        for catalog in ALL_CATALOGS {
            let slot = CatalogSlot::from(catalog).0;
            if !sync_state.active[slot] {
                continue;
            }
            let progress = state.snapshot[catalog];
            if !progress.loaded && !progress.loading && !progress.failed {
                let next_progress = CatalogProgress {
                    loading: true,
                    ..progress
                };
                state.bypass_change_detection().snapshot[catalog] = next_progress;
                sync_state.initialized[slot] = true;
                sync_state.loading[slot] = true;
                let patch = CatalogPatch {
                    catalog,
                    offset: 0,
                    entries: None,
                    progress: next_progress,
                    message: None,
                };
                commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                    entity, &patch,
                ));
                commands.queue(SpawnCatalogFetch {
                    page: entity,
                    catalog,
                    repo_root: PathBuf::from(&repo_root),
                    branch: current_branch.clone(),
                    epoch: sync_state.epochs[slot],
                    offset: 0,
                });
            }
        }
    }
}

fn cancel_stale_tasks(
    tasks: Query<(Entity, &CatalogFetchTask)>,
    pages: Query<&CatalogSyncState>,
    mut commands: Commands,
) {
    for (task_entity, task) in &tasks {
        let slot = CatalogSlot::from(task.catalog).0;
        let valid = pages
            .get(task.page)
            .is_ok_and(|sync| sync.active[slot] && sync.epochs[slot] == task.epoch);
        if !valid {
            commands.entity(task_entity).despawn();
        }
    }
}

fn autoload_selected_commit(
    mut pages: Query<
        (
            Entity,
            &mut GitState,
            Ref<PageControllerState>,
            &mut CatalogSyncState,
        ),
        Or<(
            Changed<GitState>,
            Changed<PageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, mut state, controller, mut sync_state) in &mut pages {
        let Some((repo_root, branch, commit_offset, selected_commit_missing)) =
            state.snapshot.repository.as_ref().map(|repository| {
                let missing = !controller.selected_commit.is_empty()
                    && !repository
                        .commits
                        .iter()
                        .any(|entry| entry.sha == controller.selected_commit);
                (
                    PathBuf::from(&repository.repo_root),
                    repository.branch.clone(),
                    repository.commits.len(),
                    missing,
                )
            })
        else {
            continue;
        };
        let branch_files_pending = controller.focused_panel == Panel::Branches
            && !controller.selected_branch.is_empty()
            && state.snapshot.branch_files_error.is_empty()
            && state.snapshot.branch_files_reference != controller.selected_branch;
        if branch_files_pending {
            continue;
        }
        let commits = state.snapshot.commits;
        let slot = CatalogSlot::from(GitCatalog::Commits).0;
        if selected_commit_missing
            && CommitObjectId::from(controller.selected_commit.as_str()).0
            && commit_offset < AUTO_COMMIT_LIMIT
            && commits.loaded
            && commits.has_more
            && !commits.loading
            && !commits.failed
            && sync_state.active[slot]
        {
            let next_progress = CatalogProgress {
                loading: true,
                ..commits
            };
            state.bypass_change_detection().snapshot.commits = next_progress;
            sync_state.loading[slot] = true;
            let patch = CatalogPatch {
                catalog: GitCatalog::Commits,
                offset: u32::try_from(commit_offset).unwrap_or(u32::MAX),
                entries: None,
                progress: next_progress,
                message: None,
            };
            commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                entity, &patch,
            ));
            commands.queue(SpawnCatalogFetch {
                page: entity,
                catalog: GitCatalog::Commits,
                repo_root,
                branch,
                epoch: sync_state.epochs[slot],
                offset: commit_offset,
            });
        }
    }
}
