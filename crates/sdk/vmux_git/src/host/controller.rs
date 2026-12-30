use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::page_location::PageLocationUiState;

use crate::event::RepositorySnapshot;
use crate::state::{BranchCheckout, BranchCollection, PageControllerState, Panel, SelectionReveal};

use super::runtime::Runtime;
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
        app.init_resource::<Runtime>()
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
    pub(in crate::host) controller: &'static mut PageControllerState,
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
        &mut PageControllerState,
    )> for AppliedLocation
{
    fn from(
        (cursor, url, state, controller): (
            &mut LocationCursor,
            &str,
            &GitState,
            &mut PageControllerState,
        ),
    ) -> Self {
        let fragment = PageLocationUiState::from(url).fragment;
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
        if controller.focused_panel != Panel::Branches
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

#[derive(Clone, Copy)]
pub(in crate::host) struct CommitObjectId(pub(in crate::host) bool);

impl From<&str> for CommitObjectId {
    fn from(value: &str) -> Self {
        Self(matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

pub(in crate::host) struct AppliedUrlCommit;

impl From<(&mut PageControllerState, Option<String>)> for AppliedUrlCommit {
    fn from((controller, selected_commit): (&mut PageControllerState, Option<String>)) -> Self {
        let Some(selected_commit) =
            selected_commit.filter(|commit| CommitObjectId::from(commit.as_str()).0)
        else {
            controller.selected_commit.clear();
            return Self;
        };
        controller.selected_commit = selected_commit;
        controller.focused_panel = Panel::Commits;
        Self
    }
}

#[derive(Clone, Copy)]
pub(in crate::host) struct AppliedControllerUrl(pub(in crate::host) bool);

impl From<(&mut PageControllerState, &str, crate::RouteCodec)> for AppliedControllerUrl {
    fn from(
        (controller, value, routes): (&mut PageControllerState, &str, crate::RouteCodec),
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
        if panel != Panel::Commits {
            controller.selected_commit.clear();
        }
        let selection = parsed.selection.unwrap_or_default();
        match panel {
            Panel::Branches => {
                if !selection.is_empty() && controller.selected_branch != selection {
                    controller.selected_branch = selection;
                    controller.selected_branch_path.clear();
                    controller.selected_branch_path_bytes.clear();
                }
            }
            Panel::Commits => {
                let _ = AppliedUrlCommit::from((
                    &mut *controller,
                    (!selection.is_empty()).then_some(selection),
                ));
            }
            Panel::Stash => controller.selected_stash = selection,
            Panel::Files => {}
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

impl TryFrom<(&RepositorySnapshot, BranchCollection, &str)> for BranchCheckout {
    type Error = ();

    fn try_from(
        (repository, collection, reference): (&RepositorySnapshot, BranchCollection, &str),
    ) -> Result<Self, Self::Error> {
        if reference.is_empty() || collection == BranchCollection::Tags {
            return Err(());
        }
        let branch = match collection {
            BranchCollection::Local => repository
                .branches
                .iter()
                .find(|branch| branch.name == reference),
            BranchCollection::Remote => repository
                .branches
                .iter()
                .find(|branch| branch.upstream == reference),
            BranchCollection::Tags => None,
        };
        if let Some(branch) = branch {
            if branch.current {
                return Err(());
            }
            return Ok(Self {
                branch: branch.name.clone(),
                checkout: branch.checkout.clone(),
                start_point: String::new(),
            });
        }
        if collection != BranchCollection::Remote
            || !repository
                .remote_branches
                .iter()
                .any(|entry| entry.name == reference)
        {
            return Err(());
        }
        let branch = reference
            .split_once('/')
            .map(|(_, branch)| branch)
            .unwrap_or(reference)
            .to_string();
        Ok(Self {
            branch,
            checkout: String::new(),
            start_point: reference.to_string(),
        })
    }
}

pub(super) struct SelectedBranchFile;

impl
    From<(
        &mut PageControllerState,
        &[u8],
        &[crate::event::BranchFileEntry],
        &[String],
    )> for SelectedBranchFile
{
    fn from(
        (controller, path_bytes, files, expected_paths): (
            &mut PageControllerState,
            &[u8],
            &[crate::event::BranchFileEntry],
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
        controller.focused_panel = Panel::Branches;
        controller.selected_commit.clear();
        controller.selected_branch_path = path;
        controller.selected_branch_path_bytes = path_bytes.to_vec();
        Self
    }
}

pub(super) struct ReconciledBranchSelection;

impl
    From<(
        &mut PageControllerState,
        &RepositorySnapshot,
        &crate::state::PageSnapshot,
    )> for ReconciledBranchSelection
{
    fn from(
        (controller, repository, snapshot): (
            &mut PageControllerState,
            &RepositorySnapshot,
            &crate::state::PageSnapshot,
        ),
    ) -> Self {
        let contains = |collection: BranchCollection, reference: &str| match collection {
            BranchCollection::Local => repository
                .branches
                .iter()
                .any(|entry| entry.name == reference),
            BranchCollection::Remote => repository
                .remote_branches
                .iter()
                .any(|entry| entry.name == reference),
            BranchCollection::Tags => repository.tags.iter().any(|entry| entry.name == reference),
        };
        if !contains(
            controller.selected_branch_collection,
            controller.selected_branch.as_str(),
        ) {
            let containing = if controller.selected_branch.is_empty() {
                None
            } else {
                [
                    BranchCollection::Local,
                    BranchCollection::Remote,
                    BranchCollection::Tags,
                ]
                .into_iter()
                .find(|&collection| contains(collection, controller.selected_branch.as_str()))
            };
            match containing {
                Some(collection) => controller.selected_branch_collection = collection,
                None if controller.selected_branch.is_empty()
                    || [
                        snapshot.local_branches,
                        snapshot.remote_branches,
                        snapshot.tags,
                    ]
                    .into_iter()
                    .all(|progress| progress.loaded && !progress.has_more) =>
                {
                    let selected =
                        if contains(BranchCollection::Local, controller.selected_branch.as_str()) {
                            controller.selected_branch.clone()
                        } else if let Some(current) =
                            repository.branches.iter().find(|entry| entry.current)
                        {
                            current.name.clone()
                        } else if !repository.branch.is_empty() {
                            repository.branch.clone()
                        } else {
                            repository
                                .branches
                                .first()
                                .map(|entry| entry.name.clone())
                                .unwrap_or_default()
                        };
                    controller.selected_branch = selected;
                    controller.selected_branch_collection = BranchCollection::Local;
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
        &mut PageControllerState,
        SelectionDirection,
        &RepositorySnapshot,
        &mut SelectionRevealRevision,
    )> for SelectionReveal
{
    type Error = ();

    fn try_from(
        (controller, direction, repository, revision): (
            &mut PageControllerState,
            SelectionDirection,
            &RepositorySnapshot,
            &mut SelectionRevealRevision,
        ),
    ) -> Result<Self, Self::Error> {
        let id = match controller.focused_panel {
            Panel::Commits => {
                let len = repository.commits.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .commits
                    .iter()
                    .position(|entry| entry.sha == controller.selected_commit);
                let index = match (direction, current) {
                    (SelectionDirection::Next, Some(current)) => (current + 1) % len,
                    (SelectionDirection::Next, None) => 0,
                    (SelectionDirection::Previous, Some(current)) => (current + len - 1) % len,
                    (SelectionDirection::Previous, None) => len - 1,
                };
                controller
                    .selected_commit
                    .clone_from(&repository.commits[index].sha);
                format!("git-commit-row-{index}")
            }
            Panel::Stash => {
                let len = repository.stashes.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .stashes
                    .iter()
                    .position(|entry| entry.reference == controller.selected_stash);
                let index = match (direction, current) {
                    (SelectionDirection::Next, Some(current)) => (current + 1) % len,
                    (SelectionDirection::Next, None) => 0,
                    (SelectionDirection::Previous, Some(current)) => (current + len - 1) % len,
                    (SelectionDirection::Previous, None) => len - 1,
                };
                controller
                    .selected_stash
                    .clone_from(&repository.stashes[index].reference);
                format!("git-stash-row-{index}")
            }
            Panel::Files | Panel::Branches => return Err(()),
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
