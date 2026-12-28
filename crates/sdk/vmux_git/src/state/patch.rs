use crate::event::{
    BranchEntry, BranchFileEntry, CommitEntry, GitCatalog, GitDiffRow, GitDiffViewport,
    RepositorySnapshot, StashEntry, TagEntry,
};

use super::controller::{
    DirectoryState, PageContext, PageControllerState, Projects, RepositoryPicked, SelectionReveal,
    WorkspaceChanged,
};
use super::{CatalogProgress, PageSnapshot};

#[vmux_api::contract]
pub struct DiffAppend {
    pub viewport: GitDiffViewport,
    pub rows_from: u32,
    pub rows: Vec<GitDiffRow>,
}

#[vmux_api::contract]
pub struct DiffRowsPatch {
    pub generation: u64,
    pub revision: u64,
    pub rows: Vec<GitDiffRow>,
}

#[vmux_api::contract]
pub struct RepositoryPatch {
    pub workspace: String,
    pub repository_request_id: u64,
    pub repository: Option<RepositorySnapshot>,
    pub local_branches: CatalogProgress,
    pub remote_branches: CatalogProgress,
    pub tags: CatalogProgress,
    pub commits: CatalogProgress,
    pub stashes: CatalogProgress,
    pub loading: bool,
    pub message: String,
}

#[cfg(feature = "ui")]
impl RepositoryPatch {
    pub(crate) fn from_snapshot(snapshot: &PageSnapshot) -> Self {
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
pub enum CatalogEntries {
    LocalBranches(Vec<BranchEntry>),
    RemoteBranches(Vec<BranchEntry>),
    Tags(Vec<TagEntry>),
    Commits(Vec<CommitEntry>),
    Stashes(Vec<StashEntry>),
}

#[vmux_api::contract]
pub struct CatalogPatch {
    pub catalog: GitCatalog,
    pub offset: u32,
    pub entries: Option<CatalogEntries>,
    pub progress: CatalogProgress,
    pub message: Option<String>,
}

#[vmux_api::contract]
pub struct BranchFilesPagePatch {
    pub offset: u32,
    pub files: Vec<BranchFileEntry>,
    pub total: u32,
    pub has_more: bool,
}

#[vmux_api::contract]
pub struct BranchFilesPatch {
    pub reference: String,
    pub base_ref: Option<String>,
    pub diff_paths: Option<Vec<String>>,
    pub page: Option<BranchFilesPagePatch>,
    pub diff_loading: Option<bool>,
    pub loading: bool,
    pub error: String,
}

#[vmux_api::ui_state_patch(Default)]
pub struct RepositoryUiStatePatch {
    pub context: Option<PageContext>,
    pub repository_picked: Option<RepositoryPicked>,
    pub workspace: Option<WorkspaceChanged>,
    pub projects: Option<Box<Projects>>,
    pub snapshot: Option<Box<PageSnapshot>>,
    pub diff_append: Option<Box<DiffAppend>>,
    pub diff_rows: Option<Box<DiffRowsPatch>>,
    pub repository: Option<Box<RepositoryPatch>>,
    pub catalog: Option<Box<CatalogPatch>>,
    pub branch_files: Option<Box<BranchFilesPatch>>,
    pub directory: Option<Box<DirectoryState>>,
    pub controller: Option<Box<PageControllerState>>,
    pub selection_reveal: Option<SelectionReveal>,
}

#[vmux_api::ui_state(Default, patch = RepositoryUiStatePatch, version = 17)]
pub struct RepositoryUiState {
    pub context: Option<PageContext>,
    pub repository_picked: Option<RepositoryPicked>,
    pub workspace: Option<WorkspaceChanged>,
    pub projects: Projects,
    pub snapshot: PageSnapshot,
    pub directory: DirectoryState,
    pub controller: PageControllerState,
    pub selection_reveal: Option<SelectionReveal>,
    pub diff_updates: Vec<DiffAppend>,
}

impl vmux_api::UiStateProjection<RepositoryUiStatePatch> for RepositoryUiState {
    fn apply(&mut self, patch: RepositoryUiStatePatch) {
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
