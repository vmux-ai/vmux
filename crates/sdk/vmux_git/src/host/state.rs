use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::PathIdentity;

use crate::event::{
    GitCatalog, GitDiffViewport, GitOperationError, GitOperationResult, GitRepositoryRequest,
    GitRepositorySnapshot,
};
use crate::state::{
    GitCommandLogEntry, GitPageControllerState, GitPageSnapshot, GitRepositoryPatch, GitUiState,
};

use super::controller::{GitCommitResultSequence, PendingBranchCheckout, SelectionRevealRevision};
use super::directory::GitDirectoryNavigation;
use super::read::{PageRepositorySource, SourceMatch};
use projection::ProjectionPlugin;
pub(super) use projection::{
    CatalogRevisionAccepts, CatalogRevisionFinished, CatalogRevisionStarted, GitCatalogRevision,
    GitDiffProjectionState, GitDiffRevealRanges, GitRepositoryLoadRevision, GitRepositoryRevision,
};
use retention::RetentionPlugin;
pub(super) use retention::{CachedGitPage, RetainedPageEntry, RetainedPages};

mod projection;
mod retention;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            RetentionPlugin,
            ProjectionPlugin,
        ));
    }
}

#[derive(Component, Default)]
#[require(
    vmux_ecs::UiState<GitUiState>,
    vmux_ecs::UiState<vmux_api::annotation::AnnotationUiState>,
    GitPageControllerState,
    GitDirectoryNavigation,
    PendingBranchCheckout,
    SelectionRevealRevision,
    GitCommitResultSequence,
    GitDiffRevealRanges,
    GitDiffProjectionState,
    GitCatalogRevision,
    GitRepositoryLoadRevision,
    GitRepositoryRevision,
    super::controller::LocationCursor
)]
pub(super) struct GitState {
    pub(super) snapshot: GitPageSnapshot,
}

impl From<(String, u32)> for GitState {
    fn from((workspace, nonce): (String, u32)) -> Self {
        Self {
            snapshot: GitPageSnapshot {
                workspace,
                nonce,
                loading: true,
                ..Default::default()
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct WorkspaceMatch(pub(super) bool);

impl From<(&GitPageSnapshot, &str)> for WorkspaceMatch {
    fn from((snapshot, path): (&GitPageSnapshot, &str)) -> Self {
        if path.is_empty() {
            return Self(false);
        }
        let requested = PathIdentity::lexical(path);
        if !snapshot.workspace.is_empty() && PathIdentity::lexical(&snapshot.workspace) == requested
        {
            return Self(true);
        }
        let Some(repository) = snapshot.repository.as_ref() else {
            return Self(false);
        };
        if !repository.path.is_empty() && PathIdentity::lexical(&repository.path) == requested {
            return Self(true);
        }
        Self(
            !repository.repo_root.is_empty()
                && PathIdentity::lexical(&repository.repo_root) == requested,
        )
    }
}

impl From<(&mut GitPageSnapshot, GitRepositorySnapshot, bool)> for GitRepositoryPatch {
    fn from(
        (snapshot, mut repository, refresh_catalogs): (
            &mut GitPageSnapshot,
            GitRepositorySnapshot,
            bool,
        ),
    ) -> Self {
        let repository_request_id = snapshot.repository_request_id;
        let mut same_repository = false;
        if let Some(previous) = snapshot.repository.take()
            && previous.repo_root == repository.repo_root
        {
            same_repository = true;
            repository.commits = previous.commits;
            repository.branches = previous.branches;
            repository.remote_branches = previous.remote_branches;
            repository.tags = previous.tags;
            repository.stashes = previous.stashes;
        }
        snapshot.workspace.clone_from(&repository.repo_root);
        snapshot.repository_request_id = repository_request_id;
        snapshot.repository = Some(repository);
        snapshot.nonce = snapshot.nonce.wrapping_add(1).max(1);
        if same_repository {
            if refresh_catalogs {
                snapshot.refresh_catalogs();
            }
        } else {
            snapshot.invalidate_catalogs();
        }
        snapshot.loading = false;
        snapshot.message.clear();
        Self::from_snapshot(snapshot)
    }
}

#[derive(SystemParam)]
pub(super) struct GitStates<'w, 's> {
    sources: Query<'w, 's, &'static PageRepositorySource>,
    states: Query<'w, 's, &'static mut GitState>,
    load_revisions: Query<'w, 's, &'static mut GitRepositoryLoadRevision>,
    repository_revisions: Query<'w, 's, &'static mut GitRepositoryRevision>,
    catalog_revisions: Query<'w, 's, &'static mut GitCatalogRevision>,
}

impl GitStates<'_, '_> {
    fn advance_load_revision(&mut self, entity: Entity) -> Option<u64> {
        let mut revision = self.load_revisions.get_mut(entity).ok()?;
        revision.0 = revision.0.wrapping_add(1).max(1);
        Some(revision.0)
    }

    pub(super) fn contains(&self, entity: Entity) -> bool {
        self.states.contains(entity)
    }

    pub(super) fn repository_loaded_at(&self, entity: Entity, path: &str) -> bool {
        let Ok(state) = self.states.get(entity) else {
            return false;
        };
        if state.snapshot.loading || state.snapshot.repository.is_none() {
            return false;
        }
        match self.sources.get(entity) {
            Ok(source) => SourceMatch::from((source, path)).0,
            Err(_) => WorkspaceMatch::from((&state.snapshot, path)).0,
        }
    }

    pub(super) fn repository_matches(&self, entity: Entity, path: &Path) -> bool {
        let Ok(state) = self.states.get(entity) else {
            return false;
        };
        let path = path.to_string_lossy();
        match self.sources.get(entity) {
            Ok(source) => SourceMatch::from((source, path.as_ref())).0,
            Err(_) => WorkspaceMatch::from((&state.snapshot, path.as_ref())).0,
        }
    }

    pub(super) fn repository_loading_at(&self, entity: Entity, path: &str) -> bool {
        self.states
            .get(entity)
            .is_ok_and(|s| s.snapshot.loading && WorkspaceMatch::from((&s.snapshot, path)).0)
    }

    pub(super) fn repository_loading_request(
        &self,
        entity: Entity,
        request: &GitRepositoryRequest,
    ) -> bool {
        self.states.get(entity).is_ok_and(|state| {
            state.snapshot.loading
                && state.snapshot.repository.is_some()
                && state.snapshot.repository_request_id == request.request_id
                && WorkspaceMatch::from((&state.snapshot, request.path.as_str())).0
        })
    }

    pub(super) fn repository_requested_at(
        &self,
        entity: Entity,
        path: &Path,
        revision: u64,
    ) -> bool {
        self.states.get(entity).is_ok_and(|state| {
            self.load_revisions
                .get(entity)
                .is_ok_and(|current| current.0 == revision)
                && PathIdentity::lexical(Path::new(&state.snapshot.workspace))
                    == PathIdentity::lexical(path)
        })
    }

    pub(super) fn repository_load_revision(&self, entity: Entity) -> Option<u64> {
        self.load_revisions.get(entity).ok().map(|r| r.0)
    }

    pub(super) fn reset(&mut self, entity: Entity, workspace: String) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        *state = GitState::from((workspace, state.snapshot.nonce));
        self.advance_load_revision(entity);
    }

    pub(super) fn restore(&mut self, entity: Entity, snapshot: GitPageSnapshot) -> bool {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return false;
        };
        state.snapshot = snapshot;
        self.advance_load_revision(entity);
        true
    }

    pub(super) fn clear_diff(&mut self, entity: Entity) {
        if let Ok(mut state) = self.states.get_mut(entity) {
            state.snapshot.clear_diff();
        }
    }

    pub(super) fn start_repository(
        &mut self,
        entity: Entity,
        request: &GitRepositoryRequest,
    ) -> Option<u64> {
        let mut state = self.states.get_mut(entity).ok()?;
        let current = state.snapshot.repository_request_id;
        if current != 0 && (request.request_id == 0 || request.request_id < current) {
            return None;
        }
        state.snapshot.begin_repository(request);
        self.advance_load_revision(entity)
    }

    pub(super) fn set_repository(
        &mut self,
        entity: Entity,
        repository: GitRepositorySnapshot,
        refresh_catalogs: bool,
    ) -> Option<GitRepositoryPatch> {
        let mut state = self.states.get_mut(entity).ok()?;
        let patch = GitRepositoryPatch::from((
            &mut state.bypass_change_detection().snapshot,
            repository,
            refresh_catalogs,
        ));
        if let Ok(mut revision) = self.repository_revisions.get_mut(entity) {
            revision.0 = revision.0.wrapping_add(1).max(1);
        }
        if let Ok(mut revision) = self.catalog_revisions.get_mut(entity) {
            revision.sequence = revision.sequence.wrapping_add(1).max(1);
        }
        Some(patch)
    }

    pub(super) fn prime_repository(&mut self, entity: Entity, repository: GitRepositorySnapshot) {
        if let Ok(mut state) = self.states.get_mut(entity) {
            state.snapshot.repository = Some(repository);
            state.snapshot.loading = true;
            state.snapshot.message.clear();
        }
    }

    pub(super) fn start_directory(&mut self, entity: Entity, path: &Path) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.workspace = path.to_string_lossy().into_owned();
        state.snapshot.repository_request_id = 0;
        state.snapshot.loading = true;
        state.snapshot.message.clear();
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        self.advance_load_revision(entity);
    }

    pub(super) fn finish_directory(&mut self, entity: Entity) {
        if let Ok(mut state) = self.states.get_mut(entity) {
            state.snapshot.repository = None;
            state.snapshot.loading = false;
            state.snapshot.message.clear();
        }
    }

    pub(super) fn apply_result(
        &mut self,
        entity: Entity,
        event: &GitOperationResult,
    ) -> Option<(String, u64)> {
        let mut state = self.states.get_mut(entity).ok()?;
        Self::push_log(
            &mut state,
            event.operation.clone(),
            event.message.clone(),
            event.ok,
        );
        if event.operation == "fetch" {
            state.snapshot.fetching = false;
        }
        if event.ok {
            state.snapshot.message.clear();
            if !matches!(
                event.operation.as_str(),
                "stage" | "unstage" | "discard" | "stage all" | "hunk"
            ) {
                state.snapshot.refresh_catalogs();
            }
        } else {
            state.snapshot.message.clone_from(&event.message);
        }
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        state.snapshot.result = Some(event.clone());
        state.snapshot.result_sequence = state.snapshot.result_sequence.wrapping_add(1).max(1);
        let workspace = state.snapshot.workspace.clone();
        self.advance_load_revision(entity)
            .map(|revision| (workspace, revision))
    }

    pub(super) fn apply_error(&mut self, entity: Entity, event: &GitOperationError) {
        self.apply_workspace_error(entity, event.message.clone());
    }

    pub(super) fn fail_catalog(
        &mut self,
        entity: Entity,
        catalog: GitCatalog,
        generation: u64,
        event: &GitOperationError,
    ) {
        let Ok(mut revision) = self.catalog_revisions.get_mut(entity) else {
            return;
        };
        if !CatalogRevisionFinished::from((&mut *revision, catalog, generation)).0 {
            return;
        }
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        let progress = state.snapshot.catalog_mut(catalog);
        progress.loading = false;
        progress.failed = true;
        state.snapshot.message.clone_from(&event.message);
    }

    pub(super) fn fail_branch_files(&mut self, entity: Entity, event: &GitOperationError) {
        if let Ok(mut state) = self.states.get_mut(entity) {
            state.snapshot.branch_files_loading = false;
            state.snapshot.diff_loading = false;
            state.snapshot.branch_files_error.clone_from(&event.message);
        }
    }

    pub(super) fn fail_diff(&mut self, entity: Entity, generation: u64, event: &GitOperationError) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.diff_loading = false;
        state.snapshot.diff_rows.clear();
        state.snapshot.diff_viewport = Some(GitDiffViewport {
            generation,
            revision: 0,
            first_line: 0,
            total_lines: 0,
            has_more: false,
            lines: Vec::new(),
            markers: Vec::new(),
            error: event.message.clone(),
        });
    }

    pub(super) fn fail_repository(&mut self, entity: Entity, event: &GitOperationError) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.repository = None;
        state.snapshot.diff_viewport = None;
        state.snapshot.diff_rows.clear();
        state.snapshot.branch_files.clear();
        state.snapshot.branch_diff_paths.clear();
        state.snapshot.branch_files_loading = false;
        state.snapshot.diff_loading = false;
        state.snapshot.loading = false;
        state.snapshot.message.clone_from(&event.message);
    }

    pub(super) fn apply_workspace_error(&mut self, entity: Entity, message: String) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        Self::push_log(&mut state, String::new(), message.clone(), false);
        state.snapshot.loading = false;
        state.snapshot.fetching = false;
        state.snapshot.message = message;
    }

    pub(super) fn mark_changed(&mut self, entity: Entity) -> Option<(String, u64)> {
        let mut state = self.states.get_mut(entity).ok()?;
        let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        state.bypass_change_detection().snapshot.nonce = nonce;
        let workspace = state.snapshot.workspace.clone();
        (!workspace.is_empty())
            .then(|| {
                self.advance_load_revision(entity)
                    .map(|revision| (workspace, revision))
            })
            .flatten()
    }

    pub(super) fn refresh_repository(&mut self, entity: Entity) -> Option<(String, u64)> {
        let workspace = self.states.get(entity).ok()?.snapshot.workspace.clone();
        (!workspace.is_empty())
            .then(|| {
                self.advance_load_revision(entity)
                    .map(|revision| (workspace, revision))
            })
            .flatten()
    }

    fn push_log(state: &mut GitState, operation: String, message: String, ok: bool) {
        if state.snapshot.command_log.len() >= 24 {
            state.snapshot.command_log.remove(0);
        }
        state.snapshot.command_log.push(GitCommandLogEntry {
            operation,
            message,
            ok,
        });
    }
}

#[cfg(test)]
mod tests;
