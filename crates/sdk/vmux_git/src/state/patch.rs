use crate::event::{
    GitBranchEntry, GitBranchFileEntry, GitCatalog, GitCommitEntry, GitDiffRow, GitDiffViewport,
    GitRepositorySnapshot, GitStashEntry, GitTagEntry,
};

use super::controller::{
    GitDirectoryState, GitPageContext, GitPageControllerState, GitProjects, GitRepositoryPicked,
    GitSelectionReveal, GitWorkspaceChanged,
};
use super::{GitCatalogProgress, GitPageSnapshot};

#[vmux_api::contract]
pub struct GitDiffAppend {
    pub viewport: GitDiffViewport,
    pub rows_from: u32,
    pub rows: Vec<GitDiffRow>,
}

#[vmux_api::contract]
pub struct GitDiffRowsPatch {
    pub generation: u64,
    pub revision: u64,
    pub rows: Vec<GitDiffRow>,
}

#[vmux_api::contract]
pub struct GitRepositoryPatch {
    pub workspace: String,
    pub repository_request_id: u64,
    pub repository: Option<GitRepositorySnapshot>,
    pub local_branches: GitCatalogProgress,
    pub remote_branches: GitCatalogProgress,
    pub tags: GitCatalogProgress,
    pub commits: GitCatalogProgress,
    pub stashes: GitCatalogProgress,
    pub loading: bool,
    pub message: String,
}

#[cfg(feature = "ui")]
impl GitRepositoryPatch {
    pub(crate) fn from_snapshot(snapshot: &GitPageSnapshot) -> Self {
        Self {
            workspace: snapshot.workspace.clone(),
            repository_request_id: snapshot.repository_request_id,
            repository: snapshot.repository.clone(),
            local_branches: snapshot.local_branches,
            remote_branches: snapshot.remote_branches,
            tags: snapshot.tags,
            commits: snapshot.commits,
            stashes: snapshot.stashes,
            loading: snapshot.loading,
            message: snapshot.message.clone(),
        }
    }
}

#[vmux_api::contract]
pub enum GitCatalogEntries {
    LocalBranches(Vec<GitBranchEntry>),
    RemoteBranches(Vec<GitBranchEntry>),
    Tags(Vec<GitTagEntry>),
    Commits(Vec<GitCommitEntry>),
    Stashes(Vec<GitStashEntry>),
}

#[vmux_api::contract]
pub struct GitCatalogPatch {
    pub catalog: GitCatalog,
    pub offset: u32,
    pub entries: Option<GitCatalogEntries>,
    pub progress: GitCatalogProgress,
    pub message: Option<String>,
}

#[vmux_api::contract]
pub struct GitBranchFilesPagePatch {
    pub offset: u32,
    pub files: Vec<GitBranchFileEntry>,
    pub total: u32,
    pub has_more: bool,
}

#[vmux_api::contract]
pub struct GitBranchFilesPatch {
    pub reference: String,
    pub base_ref: Option<String>,
    pub diff_paths: Option<Vec<String>>,
    pub page: Option<GitBranchFilesPagePatch>,
    pub diff_loading: Option<bool>,
    pub loading: bool,
    pub error: String,
}

#[vmux_api::ui_state_patch(Default)]
pub struct GitUiStatePatch {
    pub context: Option<GitPageContext>,
    pub repository_picked: Option<GitRepositoryPicked>,
    pub workspace: Option<GitWorkspaceChanged>,
    pub projects: Option<Box<GitProjects>>,
    pub snapshot: Option<Box<GitPageSnapshot>>,
    pub diff_append: Option<Box<GitDiffAppend>>,
    pub diff_rows: Option<Box<GitDiffRowsPatch>>,
    pub repository: Option<Box<GitRepositoryPatch>>,
    pub catalog: Option<Box<GitCatalogPatch>>,
    pub branch_files: Option<Box<GitBranchFilesPatch>>,
    pub directory: Option<Box<GitDirectoryState>>,
    pub controller: Option<Box<GitPageControllerState>>,
    pub selection_reveal: Option<GitSelectionReveal>,
}

#[vmux_api::ui_state(Default, patch = GitUiStatePatch, version = 17)]
pub struct GitUiState {
    pub context: Option<GitPageContext>,
    pub repository_picked: Option<GitRepositoryPicked>,
    pub workspace: Option<GitWorkspaceChanged>,
    pub projects: GitProjects,
    pub snapshot: GitPageSnapshot,
    pub directory: GitDirectoryState,
    pub controller: GitPageControllerState,
    pub selection_reveal: Option<GitSelectionReveal>,
    pub diff_updates: Vec<GitDiffAppend>,
}

impl vmux_api::UiStateProjection<GitUiStatePatch> for GitUiState {
    fn apply(&mut self, patch: GitUiStatePatch) {
        if let Some(context) = patch.context {
            self.context = Some(context);
        }
        if let Some(repository_picked) = patch.repository_picked {
            self.repository_picked = Some(repository_picked);
        }
        if let Some(workspace) = patch.workspace {
            self.workspace = Some(workspace);
        }
        if let Some(projects) = patch.projects {
            self.projects = *projects;
        }
        if let Some(snapshot) = patch.snapshot {
            let repository_changed = self.snapshot.repository_request_id
                != snapshot.repository_request_id
                || self.snapshot.workspace != snapshot.workspace;
            self.snapshot = *snapshot;
            self.diff_updates.clear();
            if repository_changed {
                self.selection_reveal = None;
            }
        }
        if let Some(diff_append) = patch.diff_append {
            self.diff_updates.push(*diff_append);
        }
        if let Some(diff_rows) = patch.diff_rows
            && self
                .snapshot
                .diff_viewport
                .as_ref()
                .is_some_and(|viewport| {
                    viewport.generation == diff_rows.generation
                        && viewport.revision == diff_rows.revision
                })
        {
            self.snapshot.diff_rows = diff_rows.rows;
        }
        if let Some(repository) = patch.repository {
            self.snapshot.workspace = repository.workspace;
            self.snapshot.repository_request_id = repository.repository_request_id;
            self.snapshot.repository = repository.repository;
            self.snapshot.local_branches = repository.local_branches;
            self.snapshot.remote_branches = repository.remote_branches;
            self.snapshot.tags = repository.tags;
            self.snapshot.commits = repository.commits;
            self.snapshot.stashes = repository.stashes;
            self.snapshot.loading = repository.loading;
            self.snapshot.message = repository.message;
        }
        if let Some(catalog) = patch.catalog {
            self.snapshot.apply_catalog_patch(&catalog);
        }
        if let Some(branch_files) = patch.branch_files {
            self.snapshot.apply_branch_files_patch(&branch_files);
        }
        if let Some(directory) = patch.directory {
            self.directory = *directory;
        }
        if let Some(controller) = patch.controller {
            self.controller = *controller;
        }
        if let Some(selection_reveal) = patch.selection_reveal {
            self.selection_reveal = Some(selection_reveal);
        }
    }

    fn retain(&mut self) {
        self.diff_updates.clear();
        self.selection_reveal = None;
    }
}
