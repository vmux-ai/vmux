use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::event::{GitDiscardRequest, GitRepositorySnapshot};
use crate::state::{
    GitBranchCheckout, GitBranchCollection, GitBranchPrompt, GitPageControllerState, GitPanel,
};

use super::runtime::GitRuntime;
use super::state::GitState;
use context::ContextPlugin;
use keyboard::{KeyboardPlugin, SelectionDirection};
use reconcile::ReconcilePlugin;
use selection::SelectionPlugin;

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
    }
}

#[vmux_ecs::system_set]
pub(super) enum ControllerSet {
    Reconcile,
    Operations,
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

pub(super) struct LocationCursorMut<'a>(pub(super) &'a mut LocationCursor);

impl LocationCursorMut<'_> {
    pub(super) fn apply(
        &mut self,
        url: &str,
        state: &GitState,
        controller: &mut GitPageControllerState,
    ) {
        let fragment = vmux_api::page_location::PageLocationUiState::from_url(url).fragment;
        let document = url.split('#').next().unwrap_or(url);
        if self.0.fragment != fragment
            || self.0.document != document
            || self.0.branch != controller.selected_branch
        {
            self.0.document = document.to_string();
            self.0.branch.clone_from(&controller.selected_branch);
            self.0.fragment = fragment;
            self.0.applied = false;
        }
        if self.0.applied {
            return;
        }
        if self.0.fragment.is_empty() || !self.0.fragment.starts_with("diff-") {
            self.0.applied = true;
            return;
        }
        if controller.focused_panel != GitPanel::Branches
            || state.snapshot.branch_files_reference != controller.selected_branch
            || controller.selected_branch.is_empty()
        {
            return;
        }
        let mut path = None;
        for entry in &state.snapshot.branch_files {
            if crate::GitUrl::file_hash(&entry.path_bytes) == self.0.fragment {
                path = Some(entry.path_bytes.clone());
                break;
            }
        }
        if path.is_none() {
            for candidate in &state.snapshot.branch_diff_paths {
                if crate::GitUrl::file_hash(candidate.as_bytes()) == self.0.fragment {
                    path = Some(candidate.as_bytes().to_vec());
                    break;
                }
            }
        }
        if let Some(path) = path {
            if controller.selected_branch_path_bytes != path {
                ControllerSelection(controller).select_branch_file(
                    &path,
                    &state.snapshot.branch_files,
                    &state.snapshot.branch_diff_paths,
                );
            }
            self.0.applied = true;
        } else if !state.snapshot.branch_files_loading {
            self.0.applied = true;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ControllerView<'a>(pub(super) &'a GitPageControllerState);

impl ControllerView<'_> {
    pub(super) fn selected_commit_is_object_id(self) -> bool {
        Self::is_object_id(&self.0.selected_commit)
    }

    pub(super) fn is_object_id(value: &str) -> bool {
        matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    }

    pub(super) fn default_commit(self, repository: &GitRepositorySnapshot) -> Option<&str> {
        if self.0.focused_panel != GitPanel::Commits || !self.0.selected_commit.is_empty() {
            return None;
        }
        Some(repository.commits.first()?.sha.as_str())
    }
}

pub(super) struct ControllerUrl<'a>(pub(super) &'a mut GitPageControllerState);

impl ControllerUrl<'_> {
    pub(super) fn apply_url(&mut self, value: &str) -> bool {
        let Some(panel) = crate::GitUrl::panel(value) else {
            return false;
        };
        let previous = (
            self.0.focused_panel,
            self.0.selected_branch.clone(),
            self.0.selected_commit.clone(),
            self.0.selected_stash.clone(),
            self.0.selected_abs_path.clone(),
        );
        self.select_panel(panel);
        let selection = crate::GitUrl::selection(value).unwrap_or_default();
        match panel {
            GitPanel::Branches => {
                if !selection.is_empty() && self.0.selected_branch != selection {
                    self.0.selected_branch = selection;
                    self.0.selected_branch_path.clear();
                    self.0.selected_branch_path_bytes.clear();
                }
            }
            GitPanel::Commits => {
                self.apply_url_commit((!selection.is_empty()).then_some(selection))
            }
            GitPanel::Stash => self.0.selected_stash = selection,
            GitPanel::Files => {}
        }
        previous
            != (
                self.0.focused_panel,
                self.0.selected_branch.clone(),
                self.0.selected_commit.clone(),
                self.0.selected_stash.clone(),
                self.0.selected_abs_path.clone(),
            )
    }

    pub(super) fn select_panel(&mut self, panel: GitPanel) {
        self.0.focused_panel = panel;
        if panel != GitPanel::Commits {
            self.0.selected_commit.clear();
        }
    }

    pub(super) fn apply_url_commit(&mut self, selected_commit: Option<String>) {
        let Some(selected_commit) =
            selected_commit.filter(|commit| ControllerView::is_object_id(commit))
        else {
            self.0.selected_commit.clear();
            return;
        };
        self.0.selected_commit = selected_commit;
        self.0.focused_panel = GitPanel::Commits;
    }

    pub(super) fn open_branch_prompt(&mut self, prompt: GitBranchPrompt) {
        self.0.branch_prompt = Some(prompt);
        self.0.branch_draft.clear();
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

struct ControllerSelection<'a>(&'a mut GitPageControllerState);

impl ControllerSelection<'_> {
    fn select_file(&mut self, path_bytes: &[u8], repository: &GitRepositorySnapshot) -> bool {
        let Some(entry) = repository
            .files
            .iter()
            .find(|entry| entry.path_bytes == path_bytes)
        else {
            return false;
        };
        ControllerUrl(self.0).select_panel(GitPanel::Files);
        self.0.selected_path.clone_from(&entry.path);
        self.0.selected_path_bytes.clone_from(&entry.path_bytes);
        self.0.selected_abs_path = Path::new(&repository.repo_root)
            .join(&entry.path)
            .to_string_lossy()
            .into_owned();
        true
    }

    fn select_branch_collection(&mut self, collection: GitBranchCollection) {
        self.0.branch_collection = collection;
    }

    fn select_branch(&mut self, reference: &str, repository: &GitRepositorySnapshot) -> bool {
        if !ControllerBranchCatalog(repository)
            .collection_contains(self.0.branch_collection, reference)
        {
            return false;
        }
        ControllerUrl(self.0).select_panel(GitPanel::Branches);
        self.0.selected_branch = reference.to_string();
        self.0.selected_branch_collection = self.0.branch_collection;
        self.0.selected_branch_path.clear();
        self.0.selected_branch_path_bytes.clear();
        true
    }

    fn select_branch_file(
        &mut self,
        path_bytes: &[u8],
        files: &[crate::event::GitBranchFileEntry],
        expected_paths: &[String],
    ) -> bool {
        let path = match files.iter().find(|entry| entry.path_bytes == path_bytes) {
            Some(entry) => entry.path.clone(),
            None => {
                let Some(path) = expected_paths
                    .iter()
                    .find(|path| path.as_bytes() == path_bytes)
                else {
                    return false;
                };
                path.clone()
            }
        };
        ControllerUrl(self.0).select_panel(GitPanel::Branches);
        self.0.selected_branch_path = path;
        self.0.selected_branch_path_bytes = path_bytes.to_vec();
        true
    }

    fn select_commit(&mut self, commit: &str, repository: &GitRepositorySnapshot) -> bool {
        if !repository.commits.iter().any(|entry| entry.sha == commit) {
            return false;
        }
        ControllerUrl(self.0).select_panel(GitPanel::Commits);
        self.0.selected_commit = commit.to_string();
        true
    }

    fn select_branch_diff(&mut self, repository: &GitRepositorySnapshot) {
        self.0.branch_collection = GitBranchCollection::Local;
        self.0.selected_branch_collection = GitBranchCollection::Local;
        self.0.selected_branch.clone_from(&repository.branch);
        self.0.selected_branch_path.clear();
        self.0.selected_branch_path_bytes.clear();
        ControllerUrl(self.0).select_panel(GitPanel::Branches);
    }

    fn select_stash(&mut self, reference: &str, repository: &GitRepositorySnapshot) -> bool {
        if !repository
            .stashes
            .iter()
            .any(|entry| entry.reference == reference)
        {
            return false;
        }
        ControllerUrl(self.0).select_panel(GitPanel::Stash);
        self.0.selected_stash = reference.to_string();
        true
    }
}

struct ControllerHistory<'a>(&'a mut GitPageControllerState);

impl ControllerHistory<'_> {
    fn move_commit_selection(
        &mut self,
        direction: SelectionDirection,
        repository: &GitRepositorySnapshot,
    ) -> Option<String> {
        let len = repository.commits.len();
        if len == 0 {
            return None;
        }
        let current = repository
            .commits
            .iter()
            .position(|entry| entry.sha == self.0.selected_commit)
            .unwrap_or(direction.fallback(len));
        let index = direction.index(current, len);
        self.0
            .selected_commit
            .clone_from(&repository.commits[index].sha);
        Some(format!("git-commit-row-{index}"))
    }

    fn move_stash_selection(
        &mut self,
        direction: SelectionDirection,
        repository: &GitRepositorySnapshot,
    ) -> Option<String> {
        let len = repository.stashes.len();
        if len == 0 {
            return None;
        }
        let current = repository
            .stashes
            .iter()
            .position(|entry| entry.reference == self.0.selected_stash)
            .unwrap_or(direction.fallback(len));
        let index = direction.index(current, len);
        self.0
            .selected_stash
            .clone_from(&repository.stashes[index].reference);
        Some(format!("git-stash-row-{index}"))
    }

    fn discard_file(
        &mut self,
        path_bytes: &[u8],
        repository: &GitRepositorySnapshot,
    ) -> Option<GitDiscardRequest> {
        let entry = repository
            .files
            .iter()
            .find(|entry| entry.path_bytes == path_bytes && entry.can_discard())?;
        self.0.focused_panel = GitPanel::Files;
        if self.0.confirm_discard == entry.path_bytes {
            self.0.confirm_discard.clear();
            Some(GitDiscardRequest {
                repo_root: repository.repo_root.clone(),
                path: Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned(),
                path_bytes: entry.path_bytes.clone(),
            })
        } else {
            self.0.confirm_discard.clone_from(&entry.path_bytes);
            None
        }
    }
}

struct ControllerReconcile<'a>(&'a mut GitPageControllerState);

impl ControllerReconcile<'_> {
    fn reconcile_branch_selection(
        &mut self,
        repository: &GitRepositorySnapshot,
        snapshot: &crate::state::GitPageSnapshot,
    ) {
        let catalog = ControllerBranchCatalog(repository);
        if !catalog.collection_contains(self.0.selected_branch_collection, &self.0.selected_branch)
        {
            match catalog.containing_collection(&self.0.selected_branch) {
                Some(collection) => self.0.selected_branch_collection = collection,
                None if self.0.selected_branch.is_empty() || snapshot.references_complete() => {
                    self.0.selected_branch = catalog
                        .selected_reference(GitBranchCollection::Local, &self.0.selected_branch);
                    self.0.selected_branch_collection = GitBranchCollection::Local;
                }
                None => {}
            }
        }
        let matching_branch = snapshot.branch_files_reference == self.0.selected_branch;
        let retained_branch_path = matching_branch
            && snapshot
                .branch_diff_paths
                .iter()
                .any(|path| path.as_bytes() == self.0.selected_branch_path_bytes);
        let mut next_branch_file = if matching_branch {
            snapshot
                .branch_files
                .iter()
                .find(|entry| entry.path_bytes == self.0.selected_branch_path_bytes)
        } else {
            None
        };
        if next_branch_file.is_none() && !retained_branch_path && matching_branch {
            next_branch_file = snapshot.branch_files.first();
        }
        if let Some(entry) = next_branch_file {
            self.0.selected_branch_path.clone_from(&entry.path);
            self.0
                .selected_branch_path_bytes
                .clone_from(&entry.path_bytes);
        } else if !retained_branch_path {
            self.0.selected_branch_path.clear();
            self.0.selected_branch_path_bytes.clear();
        }
    }
}

#[cfg(test)]
mod tests;
