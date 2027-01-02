use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_path::{LexicalPath, PathIdentity};

use crate::event::{
    GitDiffViewport, GitOperationError, GitOperationResult, RepositoryRequest, RepositorySnapshot,
};
use crate::state::{
    CatalogProgress, CommandLogEntry, PageControllerState, PageSnapshot, RepositoryPatch,
    RepositoryUiState,
};

use super::controller::{GitCommitResultSequence, PendingBranchCheckout, SelectionRevealRevision};
use super::directory::GitDirectoryNavigation;
use super::read::{PageRepositorySource, SourceMatch};
use projection::ProjectionPlugin;
pub(super) use projection::{
    GitCatalogRevision, GitDiffProjectionState, GitDiffRevealRanges, GitRepositoryLoadRevision,
    GitRepositoryRevision,
};
#[cfg(test)]
pub(super) use retention::CachedGitPage;
use retention::RetentionPlugin;
pub(super) use retention::{RestoredPage, RetainedPageData};

mod projection;
mod retention;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
            RetentionPlugin,
            ProjectionPlugin,
        ));
    }
}

#[derive(Component, Default)]
#[require(
    vmux_ecs::UiState<RepositoryUiState>,
    vmux_ecs::UiState<vmux_api::annotation::AnnotationUiState>,
    PageControllerState,
    GitDirectoryNavigation,
    PendingBranchCheckout,
    SelectionRevealRevision,
    GitCommitResultSequence,
    GitDiffRevealRanges,
    GitDiffProjectionState,
    GitCatalogRevision,
    super::catalog::CatalogSyncState,
    GitRepositoryLoadRevision,
    GitRepositoryRevision,
    super::controller::LocationCursor
)]
pub(super) struct GitState {
    pub(super) snapshot: PageSnapshot,
}

impl From<(String, u32)> for GitState {
    fn from((workspace, nonce): (String, u32)) -> Self {
        Self {
            snapshot: PageSnapshot {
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

impl From<(&PageSnapshot, &str)> for WorkspaceMatch {
    fn from((snapshot, path): (&PageSnapshot, &str)) -> Self {
        if path.is_empty() {
            return Self(false);
        }
        let requested = PathIdentity::from(LexicalPath(path.as_ref()));
        if !snapshot.workspace.is_empty()
            && PathIdentity::from(LexicalPath(snapshot.workspace.as_ref())) == requested
        {
            return Self(true);
        }
        let Some(repository) = snapshot.repository.as_ref() else {
            return Self(false);
        };
        if !repository.path.is_empty()
            && PathIdentity::from(LexicalPath(repository.path.as_ref())) == requested
        {
            return Self(true);
        }
        Self(
            !repository.repo_root.is_empty()
                && PathIdentity::from(LexicalPath(repository.repo_root.as_ref())) == requested,
        )
    }
}

impl From<(&mut PageSnapshot, RepositorySnapshot, bool)> for RepositoryPatch {
    fn from(
        (snapshot, mut repository, refresh_catalogs): (&mut PageSnapshot, RepositorySnapshot, bool),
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
                for progress in [
                    &mut snapshot.local_branches,
                    &mut snapshot.remote_branches,
                    &mut snapshot.tags,
                    &mut snapshot.commits,
                    &mut snapshot.stashes,
                ] {
                    *progress = CatalogProgress {
                        initialized: progress.initialized,
                        ..Default::default()
                    };
                }
            }
        } else {
            snapshot.local_branches = CatalogProgress::default();
            snapshot.remote_branches = CatalogProgress::default();
            snapshot.tags = CatalogProgress::default();
            snapshot.commits = CatalogProgress::default();
            snapshot.stashes = CatalogProgress::default();
        }
        snapshot.loading = false;
        snapshot.message.clear();
        Self::from(&*snapshot)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryLoadedAt(pub(super) bool);

impl From<(&GitState, Option<&PageRepositorySource>, &str)> for RepositoryLoadedAt {
    fn from((state, source, path): (&GitState, Option<&PageRepositorySource>, &str)) -> Self {
        let matched = match source {
            Some(source) => SourceMatch::from((source, path)).0,
            None => WorkspaceMatch::from((&state.snapshot, path)).0,
        };
        Self(!state.snapshot.loading && state.snapshot.repository.is_some() && matched)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryMatched(pub(super) bool);

impl From<(&GitState, Option<&PageRepositorySource>, &Path)> for RepositoryMatched {
    fn from((state, source, path): (&GitState, Option<&PageRepositorySource>, &Path)) -> Self {
        let path = path.to_string_lossy();
        let matched = match source {
            Some(source) => SourceMatch::from((source, path.as_ref())).0,
            None => WorkspaceMatch::from((&state.snapshot, path.as_ref())).0,
        };
        Self(matched)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryLoadingAt(pub(super) bool);

impl From<(&GitState, &str)> for RepositoryLoadingAt {
    fn from((state, path): (&GitState, &str)) -> Self {
        Self(state.snapshot.loading && WorkspaceMatch::from((&state.snapshot, path)).0)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryLoadingRequest(pub(super) bool);

impl From<(&GitState, &RepositoryRequest)> for RepositoryLoadingRequest {
    fn from((state, request): (&GitState, &RepositoryRequest)) -> Self {
        Self(
            state.snapshot.loading
                && state.snapshot.repository.is_some()
                && state.snapshot.repository_request_id == request.request_id
                && WorkspaceMatch::from((&state.snapshot, request.path.as_str())).0,
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryRequestedAt(pub(super) bool);

impl From<(&GitState, &GitRepositoryLoadRevision, &Path, u64)> for RepositoryRequestedAt {
    fn from(
        (state, current, path, revision): (&GitState, &GitRepositoryLoadRevision, &Path, u64),
    ) -> Self {
        Self(
            current.0 == revision
                && PathIdentity::from(LexicalPath(Path::new(&state.snapshot.workspace)))
                    == PathIdentity::from(LexicalPath(path)),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryReset;

impl From<(&mut GitState, &mut GitRepositoryLoadRevision, String)> for RepositoryReset {
    fn from(
        (state, revision, workspace): (&mut GitState, &mut GitRepositoryLoadRevision, String),
    ) -> Self {
        *state = GitState::from((workspace, state.snapshot.nonce));
        revision.0 = revision.0.wrapping_add(1).max(1);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryStarted(pub(super) Option<u64>);

impl
    From<(
        &mut GitState,
        &mut GitRepositoryLoadRevision,
        &RepositoryRequest,
    )> for RepositoryStarted
{
    fn from(
        (state, revision, request): (
            &mut GitState,
            &mut GitRepositoryLoadRevision,
            &RepositoryRequest,
        ),
    ) -> Self {
        let current = state.snapshot.repository_request_id;
        if current != 0 && (request.request_id == 0 || request.request_id < current) {
            return Self(None);
        }
        let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        state.snapshot = PageSnapshot::from((request, nonce));
        revision.0 = revision.0.wrapping_add(1).max(1);
        Self(Some(revision.0))
    }
}

#[derive(Clone, Copy)]
pub(super) struct DirectoryStarted;

impl From<(&mut GitState, &mut GitRepositoryLoadRevision, &Path)> for DirectoryStarted {
    fn from(
        (state, revision, path): (&mut GitState, &mut GitRepositoryLoadRevision, &Path),
    ) -> Self {
        state.snapshot.workspace = path.to_string_lossy().into_owned();
        state.snapshot.repository_request_id = 0;
        state.snapshot.loading = true;
        state.snapshot.message.clear();
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        revision.0 = revision.0.wrapping_add(1).max(1);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct OperationResultApplied(pub(super) u64);

impl
    From<(
        &mut GitState,
        &mut GitRepositoryLoadRevision,
        &GitOperationResult,
    )> for OperationResultApplied
{
    fn from(
        (state, revision, event): (
            &mut GitState,
            &mut GitRepositoryLoadRevision,
            &GitOperationResult,
        ),
    ) -> Self {
        if state.snapshot.command_log.len() >= 24 {
            state.snapshot.command_log.remove(0);
        }
        state.snapshot.command_log.push(CommandLogEntry {
            operation: event.operation.clone(),
            message: event.message.clone(),
            ok: event.ok,
        });
        if event.operation == "fetch" {
            state.snapshot.fetching = false;
        }
        if event.ok {
            state.snapshot.message.clear();
            if !matches!(
                event.operation.as_str(),
                "stage" | "unstage" | "discard" | "stage all" | "hunk"
            ) {
                for progress in [
                    &mut state.snapshot.local_branches,
                    &mut state.snapshot.remote_branches,
                    &mut state.snapshot.tags,
                    &mut state.snapshot.commits,
                    &mut state.snapshot.stashes,
                ] {
                    *progress = CatalogProgress {
                        initialized: progress.initialized,
                        ..Default::default()
                    };
                }
            }
        } else {
            state.snapshot.message.clone_from(&event.message);
        }
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        state.snapshot.result = Some(event.clone());
        state.snapshot.result_sequence = state.snapshot.result_sequence.wrapping_add(1).max(1);
        revision.0 = revision.0.wrapping_add(1).max(1);
        Self(revision.0)
    }
}

#[derive(Clone, Copy)]
pub(super) struct DiffFailed;

impl From<(&mut GitState, u64, &GitOperationError)> for DiffFailed {
    fn from((state, generation, event): (&mut GitState, u64, &GitOperationError)) -> Self {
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
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct RepositoryFailed;

impl From<(&mut GitState, &GitOperationError)> for RepositoryFailed {
    fn from((state, event): (&mut GitState, &GitOperationError)) -> Self {
        state.snapshot.repository = None;
        state.snapshot.diff_viewport = None;
        state.snapshot.diff_rows.clear();
        state.snapshot.branch_files.clear();
        state.snapshot.branch_diff_paths.clear();
        state.snapshot.branch_files_loading = false;
        state.snapshot.diff_loading = false;
        state.snapshot.loading = false;
        state.snapshot.message.clone_from(&event.message);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct WorkspaceErrorApplied;

impl From<(&mut GitState, String)> for WorkspaceErrorApplied {
    fn from((state, message): (&mut GitState, String)) -> Self {
        if state.snapshot.command_log.len() >= 24 {
            state.snapshot.command_log.remove(0);
        }
        state.snapshot.command_log.push(CommandLogEntry {
            operation: String::new(),
            message: message.clone(),
            ok: false,
        });
        state.snapshot.loading = false;
        state.snapshot.fetching = false;
        state.snapshot.message = message;
        Self
    }
}

#[cfg(test)]
mod tests;
