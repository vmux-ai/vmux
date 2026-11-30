use dioxus::prelude::*;
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::scroll::{ScrollIntoView, ScrollRetention};

use crate::event::GitRepositoryRequest;
use crate::event::{GitDiffRow, GitDiffViewport};
use crate::state::{
    GitDiffAppend, GitPageControllerState, GitPageSnapshot, GitProjects, GitUiState,
};

#[derive(Clone, Copy)]
pub(super) struct GitPageState {
    root: Signal<GitUiState>,
    pub(super) snapshot: Memo<GitPageSnapshot>,
    pub(super) controller: Memo<GitPageControllerState>,
    pub(super) projects: Memo<GitProjects>,
    pub(super) diff: GitDiffState,
    pub(super) location: Signal<vmux_api::page_location::PageLocationUiState>,
    pub(super) active_branch_file: Signal<String>,
    repository_request_sequence: Signal<u64>,
    handled_selection_reveal: Signal<u64>,
}

impl GitPageState {
    pub(super) fn use_state() -> Self {
        let binding = UiStateBinding::<GitUiState>::use_context();
        let root = binding.state;
        let state = Self {
            root,
            snapshot: binding.use_selector(|state| state.snapshot.clone()),
            controller: binding.use_selector(|state| state.controller.clone()),
            projects: binding.use_selector(|state| state.projects.clone()),
            diff: GitDiffState::new(root),
            location: UiStateBinding::<vmux_api::page_location::PageLocationUiState>::use_context()
                .state,
            active_branch_file: use_signal(String::new),
            repository_request_sequence: use_signal(|| 0),
            handled_selection_reveal: use_signal(|| 0),
        };
        state.subscribe(root);
        state
    }

    pub(super) fn request_repository(mut self, mut request: GitRepositoryRequest) {
        let retained = self.root.peek().snapshot.repository_request_id;
        let request_id = (*self.repository_request_sequence.peek())
            .max(retained)
            .wrapping_add(1)
            .max(1);
        request.request_id = request_id;
        self.repository_request_sequence.set(request_id);
        let _ = send(&request);
    }

    fn subscribe(self, mut root: Signal<GitUiState>) {
        use_effect(move || {
            let snapshot = root.read().snapshot.clone();
            self.diff.synchronize(&snapshot);
            let updates = if root.read().diff_updates.is_empty() {
                Vec::new()
            } else {
                std::mem::take(&mut root.write().diff_updates)
            };
            self.diff.append_new(&updates);
        });
        use_effect(move || {
            let root = root.read();
            let Some(request) = root.selection_reveal.as_ref() else {
                return;
            };
            if request.revision <= (self.handled_selection_reveal)() {
                return;
            }
            let mut handled = self.handled_selection_reveal;
            handled.set(request.revision);
            ScrollIntoView::nearest(&request.id);
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct GitDiffState {
    pub(super) viewport: Signal<Option<GitDiffViewport>>,
    pub(super) rows: Signal<Vec<GitDiffRow>>,
    pub(super) rows_from: Signal<Option<u32>>,
    pub(super) loading: Signal<bool>,
    update_cursor: Signal<DiffUpdateCursor>,
}

#[derive(Clone, Copy, Default)]
struct DiffUpdateCursor {
    consumed: usize,
    generation: u64,
    revision: u64,
}

impl DiffUpdateCursor {
    fn start(self, updates: &[GitDiffAppend]) -> usize {
        if self.consumed == 0 || self.consumed > updates.len() {
            return 0;
        }
        let previous = &updates[self.consumed - 1].viewport;
        if previous.generation == self.generation && previous.revision == self.revision {
            return self.consumed;
        }
        0
    }

    fn capture(&mut self, updates: &[GitDiffAppend]) {
        let Some(last) = updates.last() else {
            *self = Self::default();
            return;
        };
        self.consumed = updates.len();
        self.generation = last.viewport.generation;
        self.revision = last.viewport.revision;
    }
}

impl GitDiffState {
    fn new(root: Signal<GitUiState>) -> Self {
        Self {
            viewport: use_signal(move || root.peek().snapshot.diff_viewport.clone()),
            rows: use_signal(move || root.peek().snapshot.diff_rows.clone()),
            rows_from: use_signal(|| None),
            loading: use_signal(move || root.peek().snapshot.diff_loading),
            update_cursor: use_signal(DiffUpdateCursor::default),
        }
    }

    fn synchronize(self, snapshot: &GitPageSnapshot) {
        let mut loading = self.loading;
        if *loading.peek() != snapshot.diff_loading {
            loading.set(snapshot.diff_loading);
        }
        let replace = {
            let viewport = self.viewport.peek();
            let rows = self.rows.peek();
            Self::replaces(viewport.as_ref(), &rows, snapshot)
        };
        if !replace {
            return;
        }
        let preserve_scroll = self
            .viewport
            .peek()
            .as_ref()
            .zip(snapshot.diff_viewport.as_ref())
            .is_some_and(|(current, incoming)| {
                current.generation == incoming.generation
                    && current.first_line == incoming.first_line
            });
        if preserve_scroll {
            ScrollRetention::preserve_next_render();
        }
        let mut viewport = self.viewport;
        viewport.set(snapshot.diff_viewport.clone());
        let mut rows = self.rows;
        rows.set(snapshot.diff_rows.clone());
        let mut rows_from = self.rows_from;
        rows_from.set(None);
        let mut update_cursor = self.update_cursor;
        update_cursor.set(DiffUpdateCursor::default());
    }

    fn replaces(
        current: Option<&GitDiffViewport>,
        current_rows: &[GitDiffRow],
        snapshot: &GitPageSnapshot,
    ) -> bool {
        let incoming = snapshot.diff_viewport.as_ref();
        match (current, incoming) {
            (None, None) => false,
            (None, Some(_)) | (Some(_), None) => true,
            (Some(current), Some(incoming)) => {
                if incoming.generation != current.generation
                    || incoming.first_line != current.first_line
                {
                    return true;
                }
                if incoming.revision < current.revision {
                    return false;
                }
                incoming != current || snapshot.diff_rows != current_rows
            }
        }
    }

    fn append_new(mut self, updates: &[GitDiffAppend]) {
        let start = self.update_cursor.peek().start(updates);
        if start >= updates.len() {
            return;
        }
        let mut viewport = self.viewport.write();
        let mut rows = self.rows.write();
        let rows_from = Self::append_all_to(&mut viewport, &mut rows, &updates[start..]);
        let mut update_cursor = self.update_cursor;
        update_cursor.write().capture(updates);
        let Some(rows_from) = rows_from else {
            return;
        };
        self.rows_from.set(Some(rows_from));
        ScrollRetention::preserve_next_render();
        drop(rows);
        drop(viewport);
        let mut loading = self.loading;
        loading.set(false);
    }

    fn append_all_to(
        viewport: &mut Option<GitDiffViewport>,
        rows: &mut Vec<GitDiffRow>,
        updates: &[GitDiffAppend],
    ) -> Option<u32> {
        let mut rows_from = None;
        for update in updates {
            if let Some(changed_from) = Self::append_to(viewport, rows, update) {
                rows_from =
                    Some(rows_from.map_or(changed_from, |current: u32| current.min(changed_from)));
            }
        }
        rows_from
    }

    fn append_to(
        viewport: &mut Option<GitDiffViewport>,
        rows: &mut Vec<GitDiffRow>,
        update: &GitDiffAppend,
    ) -> Option<u32> {
        let current = viewport.as_mut()?;
        if !current.append(&update.viewport) {
            return None;
        }
        let retained = rows.partition_point(|row| row.end() <= update.rows_from);
        rows.truncate(retained);
        rows.extend(update.rows.iter().copied());
        Some(update.rows_from)
    }
}

#[cfg(test)]
mod tests;
