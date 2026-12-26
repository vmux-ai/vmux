#[cfg(any(feature = "host", test))]
use crate::event::{DiffKind, DiffLine};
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

#[cfg(any(feature = "host", test))]
impl GitDiffRowsPatch {
    pub(crate) fn project(
        lines: &[DiffLine],
        revealed: &[(usize, usize)],
        context_lines: usize,
        start: usize,
    ) -> Vec<GitDiffRow> {
        let start = start.min(lines.len());
        let mut visible = vec![false; lines.len().saturating_sub(start)];
        let scan_start = start.saturating_sub(context_lines);
        for (index, line) in lines.iter().enumerate().skip(scan_start) {
            if matches!(line.kind, DiffKind::Context) {
                continue;
            }
            let visible_start = index.saturating_sub(context_lines).max(start) - start;
            let visible_end = (index + context_lines + 1).min(lines.len()) - start;
            visible[visible_start..visible_end].fill(true);
        }
        for (revealed_start, revealed_end) in revealed {
            let revealed_start = (*revealed_start).clamp(start, lines.len()) - start;
            let revealed_end = (*revealed_end).clamp(start, lines.len()) - start;
            if revealed_start < revealed_end {
                visible[revealed_start..revealed_end].fill(true);
            }
        }
        let mut rows = Vec::new();
        let mut index = start;
        while index < lines.len() {
            if visible[index - start] {
                rows.push(GitDiffRow::Line(index as u32));
                index += 1;
                continue;
            }
            let hidden_start = index;
            while index < lines.len() && !visible[index - start] {
                index += 1;
            }
            let hidden = index - hidden_start;
            let chunk = crate::event::GitDiffRevealRequest::CHUNK as usize;
            let (reveal_start, reveal_end) = if hidden <= chunk {
                (hidden_start, index)
            } else if hidden_start == 0 {
                (index - chunk, index)
            } else {
                (hidden_start, hidden_start + chunk)
            };
            rows.push(GitDiffRow::Gap {
                start: hidden_start as u32,
                end: index as u32,
                reveal_start: reveal_start as u32,
                reveal_end: reveal_end as u32,
            });
        }
        rows
    }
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

#[cfg(feature = "host")]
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

impl GitCatalogPatch {
    fn replace_page<T: Clone>(target: &mut Vec<T>, offset: usize, page: &[T]) {
        if target.len() < offset {
            return;
        }
        target.truncate(offset);
        target.extend_from_slice(page);
    }

    pub fn apply_to(&self, snapshot: &mut GitPageSnapshot) {
        *snapshot.catalog_mut(self.catalog) = self.progress;
        if let Some(message) = self.message.as_ref() {
            snapshot.message.clone_from(message);
        }
        let Some(entries) = self.entries.as_ref() else {
            return;
        };
        let Some(repository) = snapshot.repository.as_mut() else {
            return;
        };
        let offset = self.offset as usize;
        match entries {
            GitCatalogEntries::LocalBranches(entries) => {
                Self::replace_page(&mut repository.branches, offset, entries);
            }
            GitCatalogEntries::RemoteBranches(entries) => {
                Self::replace_page(&mut repository.remote_branches, offset, entries);
            }
            GitCatalogEntries::Tags(entries) => {
                Self::replace_page(&mut repository.tags, offset, entries);
            }
            GitCatalogEntries::Commits(entries) => {
                Self::replace_page(&mut repository.commits, offset, entries);
            }
            GitCatalogEntries::Stashes(entries) => {
                Self::replace_page(&mut repository.stashes, offset, entries);
            }
        }
    }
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

impl GitBranchFilesPatch {
    pub fn apply_to(&self, snapshot: &mut GitPageSnapshot) {
        if snapshot.branch_files_reference != self.reference {
            snapshot.branch_files.clear();
            snapshot.branch_diff_paths.clear();
            snapshot.branch_files_base_ref.clear();
            snapshot.branch_files_total = 0;
            snapshot.branch_files_has_more = false;
            snapshot.branch_files_reference.clone_from(&self.reference);
        }
        if let Some(base_ref) = self.base_ref.as_ref() {
            snapshot.branch_files_base_ref.clone_from(base_ref);
        }
        if let Some(paths) = self.diff_paths.as_ref() {
            snapshot.branch_diff_paths.clone_from(paths);
        }
        if let Some(page) = self.page.as_ref() {
            GitCatalogPatch::replace_page(
                &mut snapshot.branch_files,
                page.offset as usize,
                &page.files,
            );
            snapshot.branch_files_total = page.total;
            snapshot.branch_files_has_more = page.has_more;
        }
        if let Some(diff_loading) = self.diff_loading {
            snapshot.diff_loading = diff_loading;
        }
        snapshot.branch_files_loading = self.loading;
        snapshot.branch_files_error.clone_from(&self.error);
    }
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
            catalog.apply_to(&mut self.snapshot);
        }
        if let Some(branch_files) = patch.branch_files {
            branch_files.apply_to(&mut self.snapshot);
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
