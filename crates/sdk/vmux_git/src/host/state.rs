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
use super::read::{PageRepositorySource, PageRepositorySourceOps};
use projection::ProjectionPlugin;
pub(super) use projection::{
    DiffProjectionMut, GitCatalogRevision, GitCatalogRevisionMut, GitCatalogRevisionOps,
    GitDiffProjectionState, GitDiffRevealRanges, GitDiffRevealRangesMut, GitRepositoryLoadRevision,
    GitRepositoryRevision, LoadRevisionMut,
};
use retention::RetentionPlugin;
pub(super) use retention::{CachedGitPage, RetainedPages};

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

#[derive(Clone, Copy)]
pub(super) struct GitStateOps<'a>(pub(super) &'a GitState);

impl<'a> GitStateOps<'a> {
    pub(super) fn workspace(self) -> &'a str {
        &self.0.snapshot.workspace
    }

    pub(super) fn diff_revision(self) -> u32 {
        self.0.snapshot.nonce
    }

    pub(super) fn repository(self) -> Option<&'a GitRepositorySnapshot> {
        self.0.snapshot.repository.as_ref()
    }

    fn repository_matches(self, path: &str) -> bool {
        if path.is_empty() {
            return false;
        }
        let requested = PathIdentity::lexical(path);
        if !self.0.snapshot.workspace.is_empty()
            && PathIdentity::lexical(&self.0.snapshot.workspace) == requested
        {
            return true;
        }
        let Some(repository) = self.0.snapshot.repository.as_ref() else {
            return false;
        };
        if !repository.path.is_empty() && PathIdentity::lexical(&repository.path) == requested {
            return true;
        }
        !repository.repo_root.is_empty()
            && PathIdentity::lexical(&repository.repo_root) == requested
    }

    fn repository_loading_at(self, path: &str) -> bool {
        self.0.snapshot.loading && self.repository_matches(path)
    }

    fn repository_loading_request(self, request: &GitRepositoryRequest) -> bool {
        self.0.snapshot.loading
            && self.0.snapshot.repository.is_some()
            && self.0.snapshot.repository_request_id == request.request_id
            && self.repository_matches(&request.path)
    }

    fn accepts_repository_request(self, request: &GitRepositoryRequest) -> bool {
        self.0.snapshot.repository_request_id == 0
            || (request.request_id != 0
                && request.request_id >= self.0.snapshot.repository_request_id)
    }
}

pub(super) struct GitStateMut<'a>(pub(super) &'a mut GitState);

impl GitStateMut<'_> {
    fn reset_workspace(&mut self, workspace: String) {
        let nonce = self.0.snapshot.nonce;
        self.0.snapshot = GitPageSnapshot {
            workspace,
            nonce,
            loading: true,
            ..Default::default()
        };
    }

    fn replace_repository(
        &mut self,
        mut repository: GitRepositorySnapshot,
        refresh_catalogs: bool,
    ) {
        let repository_request_id = self.0.snapshot.repository_request_id;
        let mut same_repository = false;
        if let Some(previous) = self.0.snapshot.repository.take()
            && previous.repo_root == repository.repo_root
        {
            same_repository = true;
            repository.commits = previous.commits;
            repository.branches = previous.branches;
            repository.remote_branches = previous.remote_branches;
            repository.tags = previous.tags;
            repository.stashes = previous.stashes;
        }
        self.0.snapshot.workspace.clone_from(&repository.repo_root);
        self.0.snapshot.repository_request_id = repository_request_id;
        self.0.snapshot.repository = Some(repository);
        self.0.snapshot.nonce = self.0.snapshot.nonce.wrapping_add(1).max(1);
        if same_repository {
            if refresh_catalogs {
                self.0.snapshot.refresh_catalogs();
            }
        } else {
            self.0.snapshot.invalidate_catalogs();
        }
        self.0.snapshot.loading = false;
        self.0.snapshot.message.clear();
    }

    fn prime_repository(&mut self, repository: GitRepositorySnapshot) {
        self.0.snapshot.repository = Some(repository);
        self.0.snapshot.loading = true;
        self.0.snapshot.message.clear();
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
        self.load_revisions
            .get_mut(entity)
            .ok()
            .map(|mut r| LoadRevisionMut(&mut r).advance())
    }

    pub(super) fn contains(&self, entity: Entity) -> bool {
        self.states.contains(entity)
    }

    pub(super) fn repository_loaded_at(&self, entity: Entity, path: &str) -> bool {
        let Ok(state) = self.states.get(entity) else {
            return false;
        };
        if state.snapshot.loading || GitStateOps(state).repository().is_none() {
            return false;
        }
        match self.sources.get(entity) {
            Ok(source) => PageRepositorySourceOps(source).matches(path),
            Err(_) => GitStateOps(state).repository_matches(path),
        }
    }

    pub(super) fn repository_matches(&self, entity: Entity, path: &Path) -> bool {
        let Ok(state) = self.states.get(entity) else {
            return false;
        };
        match self.sources.get(entity) {
            Ok(source) => PageRepositorySourceOps(source).matches(&path.to_string_lossy()),
            Err(_) => GitStateOps(state).repository_matches(&path.to_string_lossy()),
        }
    }

    pub(super) fn repository_loading_at(&self, entity: Entity, path: &str) -> bool {
        self.states
            .get(entity)
            .is_ok_and(|state| GitStateOps(state).repository_loading_at(path))
    }

    pub(super) fn repository_loading_request(
        &self,
        entity: Entity,
        request: &GitRepositoryRequest,
    ) -> bool {
        self.states
            .get(entity)
            .is_ok_and(|state| GitStateOps(state).repository_loading_request(request))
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
        GitStateMut(&mut state).reset_workspace(workspace);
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
        let Ok(mut state) = self.states.get_mut(entity) else {
            return None;
        };
        if !GitStateOps(&state).accepts_repository_request(request) {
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
        let Ok(mut state) = self.states.get_mut(entity) else {
            return None;
        };
        GitStateMut(state.bypass_change_detection())
            .replace_repository(repository, refresh_catalogs);
        let patch = GitRepositoryPatch::from_snapshot(&state.snapshot);
        if let Ok(mut revision) = self.repository_revisions.get_mut(entity) {
            revision.0 = revision.0.wrapping_add(1).max(1);
        }
        if let Ok(mut revision) = self.catalog_revisions.get_mut(entity) {
            GitCatalogRevisionMut(&mut revision).advance();
        }
        Some(patch)
    }

    pub(super) fn prime_repository(&mut self, entity: Entity, repository: GitRepositorySnapshot) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        GitStateMut(&mut state).prime_repository(repository);
    }

    pub(super) fn start_directory(&mut self, entity: Entity, path: &Path) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.workspace = path.to_string_lossy().into_owned();
        state.snapshot.repository_request_id = 0;
        state.snapshot.loading = true;
        state.snapshot.fetching = false;
        state.snapshot.message.clear();
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        self.advance_load_revision(entity);
    }

    pub(super) fn finish_directory(&mut self, entity: Entity) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.repository = None;
        state.snapshot.loading = false;
        state.snapshot.fetching = false;
        state.snapshot.message.clear();
    }

    pub(super) fn apply_result(
        &mut self,
        entity: Entity,
        event: &GitOperationResult,
    ) -> Option<(String, u64)> {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return None;
        };
        Self::push_log(
            &mut state,
            GitCommandLogEntry {
                operation: event.operation.clone(),
                message: event.message.clone(),
                ok: event.ok,
            },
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
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        Self::push_log(
            &mut state,
            GitCommandLogEntry {
                operation: String::new(),
                message: event.message.clone(),
                ok: false,
            },
        );
        state.snapshot.loading = false;
        state.snapshot.fetching = false;
        state.snapshot.message.clone_from(&event.message);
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
        if !GitCatalogRevisionMut(&mut revision).finish(catalog, generation) {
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
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        state.snapshot.branch_files_loading = false;
        state.snapshot.diff_loading = false;
        state.snapshot.branch_files_error.clone_from(&event.message);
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
        state.snapshot.fetching = false;
        state.snapshot.message.clone_from(&event.message);
    }

    pub(super) fn clear_fetching(&mut self, entity: Entity) {
        if let Ok(mut state) = self.states.get_mut(entity) {
            state.snapshot.fetching = false;
        }
    }

    pub(super) fn apply_workspace_error(&mut self, entity: Entity, message: String) {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return;
        };
        Self::push_log(
            &mut state,
            GitCommandLogEntry {
                operation: String::new(),
                message: message.clone(),
                ok: false,
            },
        );
        state.snapshot.loading = false;
        state.snapshot.fetching = false;
        state.snapshot.message = message;
    }

    pub(super) fn mark_changed(&mut self, entity: Entity) -> Option<(String, u64)> {
        let Ok(mut state) = self.states.get_mut(entity) else {
            return None;
        };
        let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        state.bypass_change_detection().snapshot.nonce = nonce;
        let workspace = state.snapshot.workspace.clone();
        if workspace.is_empty() {
            return None;
        }
        self.advance_load_revision(entity)
            .map(|revision| (workspace, revision))
    }

    pub(super) fn refresh_repository(&mut self, entity: Entity) -> Option<(String, u64)> {
        let workspace = self.states.get(entity).ok()?.snapshot.workspace.clone();
        if workspace.is_empty() {
            return None;
        }
        self.advance_load_revision(entity)
            .map(|revision| (workspace, revision))
    }

    fn push_log(state: &mut GitState, entry: GitCommandLogEntry) {
        if state.snapshot.command_log.len() >= 24 {
            state.snapshot.command_log.remove(0);
        }
        state.snapshot.command_log.push(entry);
    }
}

pub(super) struct CachedGitPageMut<'a>(pub(super) &'a mut CachedGitPage);

impl CachedGitPageMut<'_> {
    pub(super) fn apply_url(&mut self, url: &str) -> bool {
        if !super::controller::ControllerUrl(&mut self.0.controller).apply_url(url) {
            return false;
        }
        self.0.snapshot.clear_diff();
        true
    }
}

#[cfg(test)]
mod tests;
