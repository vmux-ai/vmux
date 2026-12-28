use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;

use crate::event::GitRepositorySnapshot;
use crate::state::{
    GitBranchCheckout, GitBranchCollection, GitPageControllerState, GitPanel, GitSelectionReveal,
};

use super::runtime::GitRuntime;
use super::state::GitState;
#[cfg(feature = "ui")]
use commands::CommandsPlugin;
#[cfg(feature = "ui")]
pub use commands::GIT_COMMAND_IDS;
use context::ContextPlugin;
use keyboard::{KeyboardPlugin, SelectionDirection};
use reconcile::ReconcilePlugin;
use selection::SelectionPlugin;

#[cfg(feature = "ui")]
mod commands;
mod context;
mod keyboard;
mod reconcile;
mod selection;

pub(super) struct ControllerPlugin;

impl Plugin for ControllerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GitRuntime>()
            .configure_sets(
                Update,
                (ControllerSet::Reconcile, ControllerSet::Operations)
                    .chain()
                    .after(super::GitUpdateSet::Jobs),
            )
            .add_plugins((
                ContextPlugin,
                KeyboardPlugin,
                SelectionPlugin,
                ReconcilePlugin,
            ));
        #[cfg(feature = "ui")]
        app.add_plugins(CommandsPlugin);
    }
}

#[vmux_ecs::system_set]
pub(super) enum ControllerSet {
    Reconcile,
    Operations,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(in crate::host) struct GitPageController {
    pub(in crate::host) state: &'static GitState,
    pub(in crate::host) controller: &'static mut GitPageControllerState,
}

#[derive(Component, Default)]
pub(super) struct PendingBranchCheckout(pub(super) String);

#[derive(Component, Default)]
pub(super) struct SelectionRevealRevision(u64);

#[derive(Component, Default)]
pub(super) struct GitCommitResultSequence(pub(super) u64);

#[derive(Component, Default)]
pub(super) struct LocationCursor {
    document: String,
    branch: String,
    fragment: String,
    applied: bool,
}

pub(super) struct AppliedLocation;

impl
    From<(
        &mut LocationCursor,
        &str,
        &GitState,
        &mut GitPageControllerState,
    )> for AppliedLocation
{
    fn from(
        (cursor, url, state, controller): (
            &mut LocationCursor,
            &str,
            &GitState,
            &mut GitPageControllerState,
        ),
    ) -> Self {
        let fragment = vmux_api::page_location::PageLocationUiState::from_url(url).fragment;
        let document = url.split('#').next().unwrap_or(url);
        if cursor.fragment != fragment
            || cursor.document != document
            || cursor.branch != controller.selected_branch
        {
            cursor.document = document.to_string();
            cursor.branch.clone_from(&controller.selected_branch);
            cursor.fragment = fragment;
            cursor.applied = false;
        }
        if cursor.applied {
            return Self;
        }
        if cursor.fragment.is_empty() || !cursor.fragment.starts_with("diff-") {
            cursor.applied = true;
            return Self;
        }
        if controller.focused_panel != GitPanel::Branches
            || state.snapshot.branch_files_reference != controller.selected_branch
            || controller.selected_branch.is_empty()
        {
            return Self;
        }
        let mut path = None;
        for entry in &state.snapshot.branch_files {
            if crate::DiffAnchor::from(entry.path_bytes.as_slice()).0 == cursor.fragment {
                path = Some(entry.path_bytes.clone());
                break;
            }
        }
        if path.is_none() {
            for candidate in &state.snapshot.branch_diff_paths {
                if crate::DiffAnchor::from(candidate.as_bytes()).0 == cursor.fragment {
                    path = Some(candidate.as_bytes().to_vec());
                    break;
                }
            }
        }
        if let Some(path) = path {
            if controller.selected_branch_path_bytes != path {
                let _ = SelectedBranchFile::from((
                    controller,
                    path.as_slice(),
                    state.snapshot.branch_files.as_slice(),
                    state.snapshot.branch_diff_paths.as_slice(),
                ));
            }
            cursor.applied = true;
        } else if !state.snapshot.branch_files_loading {
            cursor.applied = true;
        }
        Self
    }
}

pub(in crate::host) struct CommitObjectId(pub(in crate::host) bool);

impl From<&str> for CommitObjectId {
    fn from(value: &str) -> Self {
        Self(matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

pub(in crate::host) struct AppliedUrlCommit;

impl From<(&mut GitPageControllerState, Option<String>)> for AppliedUrlCommit {
    fn from((controller, selected_commit): (&mut GitPageControllerState, Option<String>)) -> Self {
        let Some(selected_commit) =
            selected_commit.filter(|commit| CommitObjectId::from(commit.as_str()).0)
        else {
            controller.selected_commit.clear();
            return Self;
        };
        controller.selected_commit = selected_commit;
        controller.focused_panel = GitPanel::Commits;
        Self
    }
}

pub(in crate::host) struct AppliedControllerUrl(pub(in crate::host) bool);

impl From<(&mut GitPageControllerState, &str, crate::RouteCodec)> for AppliedControllerUrl {
    fn from(
        (controller, value, routes): (&mut GitPageControllerState, &str, crate::RouteCodec),
    ) -> Self {
        let parsed = crate::ParsedRoute::from((routes, value));
        let Some(panel) = parsed.panel else {
            return Self(false);
        };
        let previous = (
            controller.focused_panel,
            controller.selected_branch.clone(),
            controller.selected_commit.clone(),
            controller.selected_stash.clone(),
            controller.selected_abs_path.clone(),
        );
        controller.focused_panel = panel;
        if panel != GitPanel::Commits {
            controller.selected_commit.clear();
        }
        let selection = parsed.selection.unwrap_or_default();
        match panel {
            GitPanel::Branches => {
                if !selection.is_empty() && controller.selected_branch != selection {
                    controller.selected_branch = selection;
                    controller.selected_branch_path.clear();
                    controller.selected_branch_path_bytes.clear();
                }
            }
            GitPanel::Commits => {
                let _ = AppliedUrlCommit::from((
                    &mut *controller,
                    (!selection.is_empty()).then_some(selection),
                ));
            }
            GitPanel::Stash => controller.selected_stash = selection,
            GitPanel::Files => {}
        }
        Self(
            previous
                != (
                    controller.focused_panel,
                    controller.selected_branch.clone(),
                    controller.selected_commit.clone(),
                    controller.selected_stash.clone(),
                    controller.selected_abs_path.clone(),
                ),
        )
    }
}

#[derive(Clone, Copy)]
struct ControllerBranchCatalog<'a>(&'a GitRepositorySnapshot);

impl ControllerBranchCatalog<'_> {
    fn collection_contains(self, collection: GitBranchCollection, reference: &str) -> bool {
        match collection {
            GitBranchCollection::Local => {
                self.0.branches.iter().any(|entry| entry.name == reference)
            }
            GitBranchCollection::Remote => self
                .0
                .remote_branches
                .iter()
                .any(|entry| entry.name == reference),
            GitBranchCollection::Tags => self.0.tags.iter().any(|entry| entry.name == reference),
        }
    }

    fn containing_collection(self, reference: &str) -> Option<GitBranchCollection> {
        if reference.is_empty() {
            return None;
        }
        [
            GitBranchCollection::Local,
            GitBranchCollection::Remote,
            GitBranchCollection::Tags,
        ]
        .into_iter()
        .find(|&collection| self.collection_contains(collection, reference))
    }

    fn selected_reference(self, collection: GitBranchCollection, selected: &str) -> String {
        if self.collection_contains(collection, selected) {
            return selected.to_string();
        }
        if collection == GitBranchCollection::Local
            && let Some(current) = self.0.branches.iter().find(|entry| entry.current)
        {
            return current.name.clone();
        }
        if collection == GitBranchCollection::Local && !self.0.branch.is_empty() {
            return self.0.branch.clone();
        }
        match collection {
            GitBranchCollection::Local => self.0.branches.first().map(|entry| entry.name.clone()),
            GitBranchCollection::Remote => self
                .0
                .remote_branches
                .first()
                .map(|entry| entry.name.clone()),
            GitBranchCollection::Tags => self.0.tags.first().map(|entry| entry.name.clone()),
        }
        .unwrap_or_default()
    }

    pub(super) fn eligible_branch_checkout(
        self,
        collection: GitBranchCollection,
        reference: &str,
    ) -> Option<GitBranchCheckout> {
        if reference.is_empty() || collection == GitBranchCollection::Tags {
            return None;
        }
        let branch = match collection {
            GitBranchCollection::Local => self
                .0
                .branches
                .iter()
                .find(|branch| branch.name == reference),
            GitBranchCollection::Remote => self
                .0
                .branches
                .iter()
                .find(|branch| branch.upstream == reference),
            GitBranchCollection::Tags => None,
        };
        if let Some(branch) = branch {
            if branch.current {
                return None;
            }
            return Some(GitBranchCheckout {
                branch: branch.name.clone(),
                checkout: branch.checkout.clone(),
                start_point: String::new(),
            });
        }
        if collection != GitBranchCollection::Remote
            || !self
                .0
                .remote_branches
                .iter()
                .any(|entry| entry.name == reference)
        {
            return None;
        }
        let branch = reference
            .split_once('/')
            .map(|(_, branch)| branch)
            .unwrap_or(reference)
            .to_string();
        Some(GitBranchCheckout {
            branch,
            checkout: String::new(),
            start_point: reference.to_string(),
        })
    }
}

pub(super) struct SelectedBranchFile;

impl
    From<(
        &mut GitPageControllerState,
        &[u8],
        &[crate::event::GitBranchFileEntry],
        &[String],
    )> for SelectedBranchFile
{
    fn from(
        (controller, path_bytes, files, expected_paths): (
            &mut GitPageControllerState,
            &[u8],
            &[crate::event::GitBranchFileEntry],
            &[String],
        ),
    ) -> Self {
        let path = match files.iter().find(|entry| entry.path_bytes == path_bytes) {
            Some(entry) => entry.path.clone(),
            None => {
                let Some(path) = expected_paths
                    .iter()
                    .find(|path| path.as_bytes() == path_bytes)
                else {
                    return Self;
                };
                path.clone()
            }
        };
        controller.focused_panel = GitPanel::Branches;
        controller.selected_commit.clear();
        controller.selected_branch_path = path;
        controller.selected_branch_path_bytes = path_bytes.to_vec();
        Self
    }
}

pub(super) struct ReconciledBranchSelection;

impl
    From<(
        &mut GitPageControllerState,
        &GitRepositorySnapshot,
        &crate::state::GitPageSnapshot,
    )> for ReconciledBranchSelection
{
    fn from(
        (controller, repository, snapshot): (
            &mut GitPageControllerState,
            &GitRepositorySnapshot,
            &crate::state::GitPageSnapshot,
        ),
    ) -> Self {
        let catalog = ControllerBranchCatalog(repository);
        if !catalog.collection_contains(
            controller.selected_branch_collection,
            &controller.selected_branch,
        ) {
            match catalog.containing_collection(&controller.selected_branch) {
                Some(collection) => controller.selected_branch_collection = collection,
                None if controller.selected_branch.is_empty() || snapshot.references_complete() => {
                    controller.selected_branch = catalog.selected_reference(
                        GitBranchCollection::Local,
                        &controller.selected_branch,
                    );
                    controller.selected_branch_collection = GitBranchCollection::Local;
                }
                None => {}
            }
        }
        let matching_branch = snapshot.branch_files_reference == controller.selected_branch;
        let retained_branch_path = matching_branch
            && snapshot
                .branch_diff_paths
                .iter()
                .any(|path| path.as_bytes() == controller.selected_branch_path_bytes);
        let mut next_branch_file = if matching_branch {
            snapshot
                .branch_files
                .iter()
                .find(|entry| entry.path_bytes == controller.selected_branch_path_bytes)
        } else {
            None
        };
        if next_branch_file.is_none() && !retained_branch_path && matching_branch {
            next_branch_file = snapshot.branch_files.first();
        }
        if let Some(entry) = next_branch_file {
            controller.selected_branch_path.clone_from(&entry.path);
            controller
                .selected_branch_path_bytes
                .clone_from(&entry.path_bytes);
        } else if !retained_branch_path {
            controller.selected_branch_path.clear();
            controller.selected_branch_path_bytes.clear();
        }
        Self
    }
}

impl
    TryFrom<(
        &mut GitPageControllerState,
        SelectionDirection,
        &GitRepositorySnapshot,
        &mut SelectionRevealRevision,
    )> for GitSelectionReveal
{
    type Error = ();

    fn try_from(
        (controller, direction, repository, revision): (
            &mut GitPageControllerState,
            SelectionDirection,
            &GitRepositorySnapshot,
            &mut SelectionRevealRevision,
        ),
    ) -> Result<Self, Self::Error> {
        let id = match controller.focused_panel {
            GitPanel::Commits => {
                let len = repository.commits.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .commits
                    .iter()
                    .position(|entry| entry.sha == controller.selected_commit)
                    .unwrap_or(direction.fallback(len));
                let index = direction.index(current, len);
                controller
                    .selected_commit
                    .clone_from(&repository.commits[index].sha);
                format!("git-commit-row-{index}")
            }
            GitPanel::Stash => {
                let len = repository.stashes.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .stashes
                    .iter()
                    .position(|entry| entry.reference == controller.selected_stash)
                    .unwrap_or(direction.fallback(len));
                let index = direction.index(current, len);
                controller
                    .selected_stash
                    .clone_from(&repository.stashes[index].reference);
                format!("git-stash-row-{index}")
            }
            GitPanel::Files | GitPanel::Branches => return Err(()),
        };
        revision.0 = revision.0.wrapping_add(1).max(1);
        Ok(Self {
            id,
            revision: revision.0,
        })
    }
}

#[cfg(test)]
mod tests;
