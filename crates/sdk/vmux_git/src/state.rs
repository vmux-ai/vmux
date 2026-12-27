#[cfg(any(feature = "ui", test))]
use crate::event::{DiffKind, DiffLine};
use crate::event::{
    GitBranchFileEntry, GitCatalog, GitDiffRow, GitDiffViewport, GitOperationResult,
    GitRepositorySnapshot,
};

pub use controller::{
    CheckedOutBranch, GitBranchCheckout, GitBranchCollection, GitBranchPrompt, GitCommandLogEntry,
    GitDirectoryState, GitOperationEligibility, GitPageContext, GitPageControllerState, GitPanel,
    GitProjects, GitRepositoryPicked, GitSelectionReveal, GitWorkspaceChanged, RepositoryName,
    RepositoryPath,
};
pub use patch::{
    GitBranchFilesPagePatch, GitBranchFilesPatch, GitCatalogEntries, GitCatalogPatch,
    GitDiffAppend, GitDiffRowsPatch, GitRepositoryPatch, GitUiState, GitUiStatePatch,
};

mod controller;
mod patch;

#[cfg(feature = "ui")]
pub struct CatalogProgressLookup(pub GitCatalogProgress);

#[cfg(feature = "ui")]
impl From<(&GitPageSnapshot, GitCatalog)> for CatalogProgressLookup {
    fn from((snapshot, catalog): (&GitPageSnapshot, GitCatalog)) -> Self {
        Self(snapshot.catalog(catalog))
    }
}

#[vmux_api::contract]
pub struct GitPageSnapshot {
    pub workspace: String,
    pub repository_request_id: u64,
    pub repository: Option<GitRepositorySnapshot>,
    pub diff_viewport: Option<GitDiffViewport>,
    pub diff_rows: Vec<GitDiffRow>,
    pub diff_loading: bool,
    pub branch_files: Vec<GitBranchFileEntry>,
    pub branch_diff_paths: Vec<String>,
    pub branch_files_reference: String,
    pub branch_files_base_ref: String,
    pub branch_files_total: u32,
    pub branch_files_loading: bool,
    pub branch_files_has_more: bool,
    pub branch_files_error: String,
    pub local_branches: GitCatalogProgress,
    pub remote_branches: GitCatalogProgress,
    pub tags: GitCatalogProgress,
    pub commits: GitCatalogProgress,
    pub stashes: GitCatalogProgress,
    pub command_log: Vec<GitCommandLogEntry>,
    pub result: Option<GitOperationResult>,
    pub result_sequence: u64,
    pub loading: bool,
    pub fetching: bool,
    pub message: String,
    pub nonce: u32,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub struct GitCatalogProgress {
    pub initialized: bool,
    pub loaded: bool,
    pub loading: bool,
    pub has_more: bool,
    pub failed: bool,
}

#[cfg(feature = "ui")]
impl GitCatalogProgress {
    pub(crate) fn refresh(&mut self) {
        *self = Self {
            initialized: self.initialized,
            ..Default::default()
        };
    }
}

impl Default for GitPageSnapshot {
    fn default() -> Self {
        Self {
            workspace: String::new(),
            repository_request_id: 0,
            repository: None,
            diff_viewport: None,
            diff_rows: Vec::new(),
            diff_loading: false,
            branch_files: Vec::new(),
            branch_diff_paths: Vec::new(),
            branch_files_reference: String::new(),
            branch_files_base_ref: String::new(),
            branch_files_total: 0,
            branch_files_loading: false,
            branch_files_has_more: false,
            branch_files_error: String::new(),
            local_branches: GitCatalogProgress::default(),
            remote_branches: GitCatalogProgress::default(),
            tags: GitCatalogProgress::default(),
            commits: GitCatalogProgress::default(),
            stashes: GitCatalogProgress::default(),
            command_log: Vec::new(),
            result: None,
            result_sequence: 0,
            loading: true,
            fetching: false,
            message: String::new(),
            nonce: 0,
        }
    }
}

impl GitPageSnapshot {
    #[cfg(feature = "ui")]
    pub(crate) fn references_complete(&self) -> bool {
        for progress in [self.local_branches, self.remote_branches, self.tags] {
            if !progress.loaded || progress.has_more {
                return false;
            }
        }
        true
    }

    #[cfg(feature = "ui")]
    pub(crate) fn clear_diff(&mut self) {
        self.diff_viewport = None;
        self.diff_rows.clear();
        self.diff_loading = true;
        self.branch_files.clear();
        self.branch_diff_paths.clear();
        self.branch_files_reference.clear();
        self.branch_files_total = 0;
        self.branch_files_loading = true;
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) const DIFF_CONTEXT_LINES: usize = 3;

    #[cfg(feature = "ui")]
    pub(crate) fn catalog(&self, catalog: GitCatalog) -> GitCatalogProgress {
        match catalog {
            GitCatalog::LocalBranches => self.local_branches,
            GitCatalog::RemoteBranches => self.remote_branches,
            GitCatalog::Tags => self.tags,
            GitCatalog::Commits => self.commits,
            GitCatalog::Stashes => self.stashes,
        }
    }

    pub(crate) fn catalog_mut(&mut self, catalog: GitCatalog) -> &mut GitCatalogProgress {
        match catalog {
            GitCatalog::LocalBranches => &mut self.local_branches,
            GitCatalog::RemoteBranches => &mut self.remote_branches,
            GitCatalog::Tags => &mut self.tags,
            GitCatalog::Commits => &mut self.commits,
            GitCatalog::Stashes => &mut self.stashes,
        }
    }

    pub(crate) fn apply_catalog_patch(&mut self, patch: &GitCatalogPatch) {
        *self.catalog_mut(patch.catalog) = patch.progress;
        if let Some(message) = patch.message.as_ref() {
            self.message.clone_from(message);
        }
        let Some(entries) = patch.entries.as_ref() else {
            return;
        };
        let Some(repository) = self.repository.as_mut() else {
            return;
        };
        let offset = patch.offset as usize;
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

    pub(crate) fn apply_branch_files_patch(&mut self, patch: &GitBranchFilesPatch) {
        if self.branch_files_reference != patch.reference {
            self.branch_files.clear();
            self.branch_diff_paths.clear();
            self.branch_files_base_ref.clear();
            self.branch_files_total = 0;
            self.branch_files_has_more = false;
            self.branch_files_reference.clone_from(&patch.reference);
        }
        if let Some(base_ref) = patch.base_ref.as_ref() {
            self.branch_files_base_ref.clone_from(base_ref);
        }
        if let Some(paths) = patch.diff_paths.as_ref() {
            self.branch_diff_paths.clone_from(paths);
        }
        if let Some(page) = patch.page.as_ref() {
            Self::replace_page(&mut self.branch_files, page.offset as usize, &page.files);
            self.branch_files_total = page.total;
            self.branch_files_has_more = page.has_more;
        }
        if let Some(diff_loading) = patch.diff_loading {
            self.diff_loading = diff_loading;
        }
        self.branch_files_loading = patch.loading;
        self.branch_files_error.clone_from(&patch.error);
    }

    fn replace_page<T: Clone>(target: &mut Vec<T>, offset: usize, page: &[T]) {
        if target.len() < offset {
            return;
        }
        target.truncate(offset);
        target.extend_from_slice(page);
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn loading(request: &crate::event::GitRepositoryRequest, nonce: u32) -> Self {
        Self {
            workspace: request.path.clone(),
            repository_request_id: request.request_id,
            repository: Some(GitRepositorySnapshot::loading(request)),
            diff_loading: true,
            branch_files_loading: true,
            nonce,
            loading: true,
            ..Default::default()
        }
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn begin_repository(&mut self, request: &crate::event::GitRepositoryRequest) {
        let nonce = self.nonce.wrapping_add(1).max(1);
        *self = Self::loading(request, nonce);
    }

    #[cfg(feature = "ui")]
    pub(crate) fn invalidate_catalogs(&mut self) {
        self.local_branches = GitCatalogProgress::default();
        self.remote_branches = GitCatalogProgress::default();
        self.tags = GitCatalogProgress::default();
        self.commits = GitCatalogProgress::default();
        self.stashes = GitCatalogProgress::default();
    }

    #[cfg(feature = "ui")]
    pub(crate) fn refresh_catalogs(&mut self) {
        self.local_branches.refresh();
        self.remote_branches.refresh();
        self.tags.refresh();
        self.commits.refresh();
        self.stashes.refresh();
    }

    #[cfg(feature = "ui")]
    pub(crate) fn has_failed_catalog(&self) -> bool {
        [
            self.local_branches,
            self.remote_branches,
            self.tags,
            self.commits,
            self.stashes,
        ]
        .into_iter()
        .any(|progress| progress.failed)
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn append_diff(&mut self, next: &GitDiffViewport) -> bool {
        self.diff_viewport
            .as_mut()
            .is_some_and(|current| current.append(next))
    }

    #[cfg(feature = "ui")]
    pub(crate) fn can_append_diff(&self, next: &GitDiffViewport) -> bool {
        self.diff_viewport
            .as_ref()
            .is_some_and(|current| current.can_append(next))
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn append_diff_patch(
        &mut self,
        next: GitDiffViewport,
        revealed: &[(usize, usize)],
    ) -> Option<GitDiffAppend> {
        let previous_lines = self
            .diff_viewport
            .as_ref()
            .map(|viewport| u32::try_from(viewport.lines.len()).unwrap_or(u32::MAX))
            .unwrap_or_default();
        let requested_from = previous_lines
            .saturating_sub(u32::try_from(Self::DIFF_CONTEXT_LINES + 1).unwrap_or(u32::MAX));
        let first = self
            .diff_rows
            .partition_point(|row| row.end() <= requested_from);
        let rows_from = self
            .diff_rows
            .get(first)
            .copied()
            .map(GitDiffRow::start)
            .unwrap_or(requested_from);
        if !self.append_diff(&next) {
            return None;
        }
        self.diff_loading = false;
        let rows = self
            .diff_viewport
            .as_ref()
            .map(|viewport| {
                Self::projected_diff_rows(
                    &viewport.lines,
                    revealed,
                    Self::DIFF_CONTEXT_LINES,
                    rows_from as usize,
                )
            })
            .unwrap_or_default();
        self.diff_rows.retain(|row| row.end() <= rows_from);
        self.diff_rows.extend(rows.iter().copied());
        Some(GitDiffAppend {
            viewport: next,
            rows_from,
            rows,
        })
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn project_diff_rows(&mut self, revealed: &[(usize, usize)], context_lines: usize) {
        let Some(viewport) = self.diff_viewport.as_ref() else {
            self.diff_rows.clear();
            return;
        };
        self.diff_rows = Self::projected_diff_rows(&viewport.lines, revealed, context_lines, 0);
    }

    #[cfg(any(feature = "ui", test))]
    fn projected_diff_rows(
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

#[cfg(test)]
mod tests;
