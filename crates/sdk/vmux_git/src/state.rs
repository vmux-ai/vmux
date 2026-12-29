use crate::event::{
    BranchFileEntry, GitCatalog, GitDiffRow, GitDiffViewport, GitOperationResult,
    RepositorySnapshot,
};
#[cfg(any(feature = "ui", test))]
use crate::event::{DiffKind, DiffLine};

pub use controller::{
    BranchCheckout, BranchCollection, BranchPrompt, CheckedOutBranch, CommandLogEntry,
    DirectoryState, OperationEligibility, PageContext, PageControllerState, Panel, Projects,
    RepositoryName, RepositoryPath, RepositoryPicked, SelectionReveal, WorkspaceChanged,
};
pub use patch::{
    BranchFilesPagePatch, BranchFilesPatch, CatalogEntries, CatalogPatch, DiffAppend,
    DiffRowsPatch, RepositoryPatch, RepositoryUiState, RepositoryUiStatePatch,
};

mod controller;
mod patch;

#[cfg(any(feature = "ui", test))]
impl From<(&[DiffLine], &[(usize, usize)], usize, usize)> for DiffRowsPatch {
    fn from(
        (lines, revealed, context_lines, start): (&[DiffLine], &[(usize, usize)], usize, usize),
    ) -> Self {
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
        let chunk = crate::event::DiffRevealRequest::CHUNK as usize;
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
        Self {
            generation: 0,
            revision: 0,
            rows,
        }
    }
}

#[cfg(feature = "ui")]
pub struct CatalogProgressLookup(pub CatalogProgress);

#[cfg(feature = "ui")]
impl From<(&PageSnapshot, GitCatalog)> for CatalogProgressLookup {
    fn from((snapshot, catalog): (&PageSnapshot, GitCatalog)) -> Self {
        Self(snapshot.catalog(catalog))
    }
}

#[vmux_api::contract]
pub struct PageSnapshot {
    pub workspace: String,
    pub repository_request_id: u64,
    pub repository: Option<RepositorySnapshot>,
    pub diff_viewport: Option<GitDiffViewport>,
    pub diff_rows: Vec<GitDiffRow>,
    pub diff_loading: bool,
    pub branch_files: Vec<BranchFileEntry>,
    pub branch_diff_paths: Vec<String>,
    pub branch_files_reference: String,
    pub branch_files_base_ref: String,
    pub branch_files_total: u32,
    pub branch_files_loading: bool,
    pub branch_files_has_more: bool,
    pub branch_files_error: String,
    pub local_branches: CatalogProgress,
    pub remote_branches: CatalogProgress,
    pub tags: CatalogProgress,
    pub commits: CatalogProgress,
    pub stashes: CatalogProgress,
    pub command_log: Vec<CommandLogEntry>,
    pub result: Option<GitOperationResult>,
    pub result_sequence: u64,
    pub loading: bool,
    pub fetching: bool,
    pub message: String,
    pub nonce: u32,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub struct CatalogProgress {
    pub initialized: bool,
    pub loaded: bool,
    pub loading: bool,
    pub has_more: bool,
    pub failed: bool,
}

impl Default for PageSnapshot {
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
            local_branches: CatalogProgress::default(),
            remote_branches: CatalogProgress::default(),
            tags: CatalogProgress::default(),
            commits: CatalogProgress::default(),
            stashes: CatalogProgress::default(),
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

impl<'a> Extend<&'a CatalogPatch> for PageSnapshot {
    fn extend<T: IntoIterator<Item = &'a CatalogPatch>>(&mut self, iter: T) {
        for patch in iter {
            *self.catalog_mut(patch.catalog) = patch.progress;
            if let Some(message) = patch.message.as_ref() {
                self.message.clone_from(message);
            }
            let Some(entries) = patch.entries.as_ref() else {
                continue;
            };
            let Some(repository) = self.repository.as_mut() else {
                continue;
            };
            let offset = patch.offset as usize;
            match entries {
                CatalogEntries::LocalBranches(entries) => {
                    if repository.branches.len() >= offset {
                        repository.branches.truncate(offset);
                        repository.branches.extend_from_slice(entries);
                    }
                }
                CatalogEntries::RemoteBranches(entries) => {
                    if repository.remote_branches.len() >= offset {
                        repository.remote_branches.truncate(offset);
                        repository.remote_branches.extend_from_slice(entries);
                    }
                }
                CatalogEntries::Tags(entries) => {
                    if repository.tags.len() >= offset {
                        repository.tags.truncate(offset);
                        repository.tags.extend_from_slice(entries);
                    }
                }
                CatalogEntries::Commits(entries) => {
                    if repository.commits.len() >= offset {
                        repository.commits.truncate(offset);
                        repository.commits.extend_from_slice(entries);
                    }
                }
                CatalogEntries::Stashes(entries) => {
                    if repository.stashes.len() >= offset {
                        repository.stashes.truncate(offset);
                        repository.stashes.extend_from_slice(entries);
                    }
                }
            }
        }
    }
}

impl<'a> Extend<&'a BranchFilesPatch> for PageSnapshot {
    fn extend<T: IntoIterator<Item = &'a BranchFilesPatch>>(&mut self, iter: T) {
        for patch in iter {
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
                let offset = page.offset as usize;
                if self.branch_files.len() >= offset {
                    self.branch_files.truncate(offset);
                    self.branch_files.extend_from_slice(&page.files);
                }
                self.branch_files_total = page.total;
                self.branch_files_has_more = page.has_more;
            }
            if let Some(diff_loading) = patch.diff_loading {
                self.diff_loading = diff_loading;
            }
            self.branch_files_loading = patch.loading;
            self.branch_files_error.clone_from(&patch.error);
        }
    }
}

impl PageSnapshot {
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
    pub(crate) fn catalog(&self, catalog: GitCatalog) -> CatalogProgress {
        match catalog {
            GitCatalog::LocalBranches => self.local_branches,
            GitCatalog::RemoteBranches => self.remote_branches,
            GitCatalog::Tags => self.tags,
            GitCatalog::Commits => self.commits,
            GitCatalog::Stashes => self.stashes,
        }
    }

    pub(crate) fn catalog_mut(&mut self, catalog: GitCatalog) -> &mut CatalogProgress {
        match catalog {
            GitCatalog::LocalBranches => &mut self.local_branches,
            GitCatalog::RemoteBranches => &mut self.remote_branches,
            GitCatalog::Tags => &mut self.tags,
            GitCatalog::Commits => &mut self.commits,
            GitCatalog::Stashes => &mut self.stashes,
        }
    }

    pub(crate) fn apply_catalog_patch(&mut self, patch: &CatalogPatch) {
        self.extend([patch]);
    }

    pub(crate) fn apply_branch_files_patch(&mut self, patch: &BranchFilesPatch) {
        self.extend([patch]);
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn loading(request: &crate::event::RepositoryRequest, nonce: u32) -> Self {
        Self {
            workspace: request.path.clone(),
            repository_request_id: request.request_id,
            repository: Some(RepositorySnapshot::loading(request)),
            diff_loading: true,
            branch_files_loading: true,
            nonce,
            loading: true,
            ..Default::default()
        }
    }

    #[cfg(any(feature = "ui", test))]
    pub(crate) fn begin_repository(&mut self, request: &crate::event::RepositoryRequest) {
        let nonce = self.nonce.wrapping_add(1).max(1);
        *self = Self::loading(request, nonce);
    }

    #[cfg(feature = "ui")]
    pub(crate) fn invalidate_catalogs(&mut self) {
        self.local_branches = CatalogProgress::default();
        self.remote_branches = CatalogProgress::default();
        self.tags = CatalogProgress::default();
        self.commits = CatalogProgress::default();
        self.stashes = CatalogProgress::default();
    }

    #[cfg(feature = "ui")]
    pub(crate) fn refresh_catalogs(&mut self) {
        for progress in [
            &mut self.local_branches,
            &mut self.remote_branches,
            &mut self.tags,
            &mut self.commits,
            &mut self.stashes,
        ] {
            *progress = CatalogProgress {
                initialized: progress.initialized,
                ..Default::default()
            };
        }
    }

    #[cfg(feature = "ui")]
    pub(crate) fn has_failed_catalog(&self) -> bool {
        self.local_branches.failed
            || self.remote_branches.failed
            || self.tags.failed
            || self.commits.failed
            || self.stashes.failed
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
    ) -> Option<DiffAppend> {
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
                DiffRowsPatch::from((
                    viewport.lines.as_slice(),
                    revealed,
                    Self::DIFF_CONTEXT_LINES,
                    rows_from as usize,
                ))
                .rows
            })
            .unwrap_or_default();
        self.diff_rows.retain(|row| row.end() <= rows_from);
        self.diff_rows.extend(rows.iter().copied());
        Some(DiffAppend {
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
        self.diff_rows =
            DiffRowsPatch::from((viewport.lines.as_slice(), revealed, context_lines, 0)).rows;
    }
}

#[cfg(test)]
mod tests;
