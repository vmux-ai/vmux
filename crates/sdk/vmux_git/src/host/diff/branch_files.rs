use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{GitBranchFilesNextRequest, GitBranchFilesRetryRequest};
use crate::state::{
    GitBranchFilesPagePatch, GitBranchFilesPatch, GitPageControllerState, GitPanel, GitUiState,
};

use super::super::job::{BranchFilesJob, GitForegroundRead};
use super::super::job_runner::{GitJob, QueuedGitJobs};
use super::super::repository::{BranchFilesCatalog, GitRepository};
use super::super::state::GitState;
use super::{BranchDiffContinuationOf, BranchDiffCursor, DiffPhaseSet};

pub(super) struct BranchFilesPlugin;

impl Plugin for BranchFilesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitBranchFilesNextRequest,
            GitBranchFilesRetryRequest,
        )>())
        .add_observer(cleanup_continuations)
        .add_observer(load_next)
        .add_observer(retry)
        .add_systems(Update, sync.in_set(DiffPhaseSet::BranchFiles));
    }
}

#[derive(Component, Clone)]
pub(in crate::host) struct GitBranchFilesQuery {
    pub(in crate::host) repository: PathBuf,
    pub(in crate::host) reference: String,
    pub(in crate::host) generation: u64,
    pub(in crate::host) page_revision: u32,
    pub(in crate::host) catalog: BranchFilesCatalog,
    pub(in crate::host) ready: bool,
}

impl GitBranchFilesQuery {
    pub(in crate::host) const PAGE_SIZE: usize = 80;

    #[cfg(test)]
    pub(in crate::host) fn for_test(generation: u64) -> Self {
        Self {
            repository: PathBuf::from("/repo"),
            reference: "main".to_string(),
            generation,
            page_revision: 1,
            catalog: BranchFilesCatalog::default(),
            ready: false,
        }
    }
}

fn cleanup_continuations(
    trigger: On<Remove<BranchDiffCursor>>,
    continuations: Query<(Entity, &BranchDiffContinuationOf)>,
    mut commands: Commands,
) {
    let owner = trigger.event_target();
    for (entity, parent) in &continuations {
        if parent.0 == owner {
            commands.entity(entity).try_despawn();
        }
    }
}

fn sync(
    mut pages: Query<(
        Entity,
        &mut GitState,
        &GitPageControllerState,
        Option<&GitBranchFilesQuery>,
    )>,
    queued_jobs: QueuedGitJobs<BranchFilesJob>,
    mut commands: Commands,
) {
    for (entity, mut state, controller, current) in &mut pages {
        if controller.focused_panel != GitPanel::Branches || controller.selected_branch.is_empty() {
            continue;
        }
        let repo_root = PathBuf::from(&state.snapshot.workspace);
        if repo_root.as_os_str().is_empty() {
            continue;
        }
        let page_revision = state.snapshot.nonce;
        if current.is_some_and(|current| {
            current.repository == repo_root
                && current.reference == controller.selected_branch
                && current.page_revision == page_revision
        }) {
            continue;
        }
        let generation = current
            .map(|current| current.generation)
            .unwrap_or_default()
            .wrapping_add(1)
            .max(1);
        let patch = GitBranchFilesPatch {
            reference: controller.selected_branch.clone(),
            base_ref: None,
            diff_paths: None,
            page: None,
            diff_loading: Some(true),
            loading: true,
            error: String::new(),
        };
        state
            .bypass_change_detection()
            .snapshot
            .apply_branch_files_patch(&patch);
        commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
            entity, &patch,
        ));
        queued_jobs.cancel_for(entity, &mut commands);
        commands.entity(entity).insert(GitBranchFilesQuery {
            repository: repo_root.clone(),
            reference: controller.selected_branch.clone(),
            generation,
            page_revision,
            catalog: BranchFilesCatalog::default(),
            ready: false,
        });
        commands.spawn((
            GitJob::new(entity),
            GitForegroundRead,
            GitRepository::at(repo_root),
            BranchFilesJob {
                reference: controller.selected_branch.clone(),
                generation,
            },
        ));
    }
}

fn load_next(
    trigger: On<UiEvent<GitBranchFilesNextRequest>>,
    mut pages: Query<(
        &mut GitState,
        &GitPageControllerState,
        &mut GitBranchFilesQuery,
    )>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((mut state, controller, query)) = pages.get_mut(entity) else {
        return;
    };
    if state.snapshot.branch_files_loading
        || !state.snapshot.branch_files_has_more
        || query.reference != controller.selected_branch
    {
        return;
    }
    let offset = state.snapshot.branch_files.len();
    let page = query.catalog.page(offset, GitBranchFilesQuery::PAGE_SIZE);
    let patch = GitBranchFilesPatch {
        reference: query.reference.clone(),
        base_ref: None,
        diff_paths: None,
        page: Some(GitBranchFilesPagePatch {
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
            files: page.files,
            total: page.total,
            has_more: page.has_more,
        }),
        diff_loading: None,
        loading: false,
        error: String::new(),
    };
    state
        .bypass_change_detection()
        .snapshot
        .apply_branch_files_patch(&patch);
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        entity, &patch,
    ));
}

fn retry(
    trigger: On<UiEvent<GitBranchFilesRetryRequest>>,
    mut states: Query<&mut GitState>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut state) = states.get_mut(entity) else {
        return;
    };
    if state.snapshot.branch_files_error.is_empty() {
        return;
    }
    let patch = GitBranchFilesPatch {
        reference: state.snapshot.branch_files_reference.clone(),
        base_ref: None,
        diff_paths: None,
        page: None,
        diff_loading: Some(true),
        loading: false,
        error: String::new(),
    };
    state
        .bypass_change_detection()
        .snapshot
        .apply_branch_files_patch(&patch);
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        entity, &patch,
    ));
    commands.entity(entity).remove::<GitBranchFilesQuery>();
}
