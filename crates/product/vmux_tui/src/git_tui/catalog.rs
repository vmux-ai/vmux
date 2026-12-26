use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, UiEvent, UiPlugin, UiStateWrite};
use vmux_git::event::{GitCatalog, GitCatalogNextRequest, GitCatalogRetryRequest};
use vmux_git::state::{
    GitCatalogEntries, GitCatalogPatch, GitCatalogProgress, GitPageControllerState, GitPanel,
    GitUiState,
};
use vmux_git::{GitCatalogPage, GitError, GitRuntime, GitState, GitTask, GitUpdateSet};

const PAGE_SIZE: usize = 40;

pub(super) struct GitTuiCatalogPlugin;

impl Plugin for GitTuiCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitCatalogNextRequest,
            GitCatalogRetryRequest,
        )>())
        .add_observer(load_next)
        .add_observer(retry)
        .add_systems(
            Update,
            (reconcile, poll_tasks)
                .chain()
                .in_set(GitUpdateSet::Catalog),
        );
    }
}

#[derive(Component)]
struct CatalogLoadTask {
    page: Entity,
    repo_root: String,
    branch: String,
    catalog: GitCatalog,
    offset: usize,
    task: GitTask<Result<GitCatalogPage, GitError>>,
}

fn spawn_catalog_load(
    page: Entity,
    state: &mut Mut<GitState>,
    catalog: GitCatalog,
    offset: usize,
    runtime: &GitRuntime,
    wake: Option<std::task::Waker>,
    commands: &mut Commands,
) {
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let repo_root = repository.repo_root.clone();
    let branch = repository.branch.clone();
    let progress = state.snapshot.catalog(catalog);
    let next_progress = GitCatalogProgress {
        loading: true,
        failed: false,
        ..progress
    };
    *state
        .bypass_change_detection()
        .snapshot
        .catalog_mut(catalog) = next_progress;
    let patch = GitCatalogPatch {
        catalog,
        offset: u32::try_from(offset).unwrap_or(u32::MAX),
        entries: None,
        progress: next_progress,
        message: None,
    };
    commands.trigger(UiStateWrite::<GitUiState>::from_event(page, &patch));
    let root_path = PathBuf::from(&repo_root);
    let branch_for_task = branch.clone();
    if let Ok(task) = runtime.interactive.try_spawn(wake, move || {
        GitCatalogPage::load(&root_path, catalog, &branch_for_task, offset, PAGE_SIZE)
    }) {
        commands.spawn(CatalogLoadTask {
            page,
            repo_root,
            branch,
            catalog,
            offset,
            task,
        });
    }
}

fn reconcile(
    mut pages: Query<
        (Entity, &mut GitState, &GitPageControllerState),
        Or<(Changed<GitState>, Changed<GitPageControllerState>)>,
    >,
    runtime: Res<GitRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (page, mut state, controller) in &mut pages {
        if state.snapshot.repository.is_none() {
            continue;
        }
        let mut requested = vec![GitCatalog::LocalBranches];
        match controller.focused_panel {
            GitPanel::Branches => requested.push(controller.branch_collection.into()),
            GitPanel::Commits => requested.push(GitCatalog::Commits),
            GitPanel::Stash => requested.push(GitCatalog::Stashes),
            GitPanel::Files => {}
        }
        requested.dedup();
        for catalog in requested {
            let progress = state.snapshot.catalog(catalog);
            if !progress.loaded && !progress.loading && !progress.failed {
                spawn_catalog_load(
                    page,
                    &mut state,
                    catalog,
                    0,
                    &runtime,
                    wake.clone(),
                    &mut commands,
                );
            }
        }
    }
}

fn load_next(
    trigger: On<UiEvent<GitCatalogNextRequest>>,
    mut pages: Query<&mut GitState>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok(mut state) = pages.get_mut(page) else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    if !progress.loaded || progress.loading || !progress.has_more {
        return;
    }
    let offset = state
        .snapshot
        .repository
        .as_ref()
        .map_or(0, |repo| repo.catalog_len(catalog));
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    spawn_catalog_load(
        page,
        &mut state,
        catalog,
        offset,
        &runtime,
        wake,
        &mut commands,
    );
}

fn retry(
    trigger: On<UiEvent<GitCatalogRetryRequest>>,
    mut pages: Query<&mut GitState>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok(mut state) = pages.get_mut(page) else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    if !progress.failed || progress.loading {
        return;
    }
    let offset = state
        .snapshot
        .repository
        .as_ref()
        .map_or(0, |repo| repo.catalog_len(catalog));
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    spawn_catalog_load(
        page,
        &mut state,
        catalog,
        offset,
        &runtime,
        wake,
        &mut commands,
    );
}

fn poll_tasks(
    mut tasks: Query<(Entity, &mut CatalogLoadTask)>,
    mut pages: Query<&mut GitState>,
    mut commands: Commands,
) {
    for (entity, mut load) in &mut tasks {
        let Some(result) = load.task.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        let Ok(mut state) = pages.get_mut(load.page) else {
            continue;
        };
        let matches = state
            .snapshot
            .repository
            .as_ref()
            .is_some_and(|repo| repo.repo_root == load.repo_root && repo.branch == load.branch);
        if !matches {
            continue;
        }
        let current = state.snapshot.catalog(load.catalog);
        let patch = match result {
            Ok(Ok(page)) => {
                let (entries, has_more) = match page {
                    GitCatalogPage::LocalBranches(items, more) => {
                        (GitCatalogEntries::LocalBranches(items), more)
                    }
                    GitCatalogPage::RemoteBranches(items, more) => {
                        (GitCatalogEntries::RemoteBranches(items), more)
                    }
                    GitCatalogPage::Tags(items, more) => (GitCatalogEntries::Tags(items), more),
                    GitCatalogPage::Commits(items, more) => {
                        (GitCatalogEntries::Commits(items), more)
                    }
                    GitCatalogPage::Stashes(items, more) => {
                        (GitCatalogEntries::Stashes(items), more)
                    }
                };
                GitCatalogPatch {
                    catalog: load.catalog,
                    offset: u32::try_from(load.offset).unwrap_or(u32::MAX),
                    entries: Some(entries),
                    progress: GitCatalogProgress {
                        initialized: true,
                        loaded: true,
                        loading: false,
                        has_more,
                        failed: false,
                    },
                    message: None,
                }
            }
            Ok(Err(error)) => GitCatalogPatch {
                catalog: load.catalog,
                offset: u32::try_from(load.offset).unwrap_or(u32::MAX),
                entries: None,
                progress: GitCatalogProgress {
                    loading: false,
                    failed: true,
                    ..current
                },
                message: Some(error.0),
            },
            Err(_) => GitCatalogPatch {
                catalog: load.catalog,
                offset: u32::try_from(load.offset).unwrap_or(u32::MAX),
                entries: None,
                progress: GitCatalogProgress {
                    loading: false,
                    failed: true,
                    ..current
                },
                message: Some("catalog worker failed".to_string()),
            },
        };
        patch.apply_to(&mut state.bypass_change_detection().snapshot);
        commands.trigger(UiStateWrite::<GitUiState>::from_event(load.page, &patch));
    }
}
