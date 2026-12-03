use dioxus::prelude::*;
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::scroll::{ScrollIntoView, ScrollRetention};

use crate::event::{GitDiffRow, GitDiffViewport, GitRepositoryRequest};
use crate::state::{
    GitDiffAppend, GitPageControllerState, GitPageSnapshot, GitProjects, GitUiState,
};

#[derive(Clone, Copy)]
pub(crate) struct GitPageState {
    root: Signal<GitUiState>,
    pub(crate) snapshot: Memo<GitPageSnapshot>,
    pub(crate) controller: Memo<GitPageControllerState>,
    pub(crate) projects: Memo<GitProjects>,
    pub(crate) diff: GitDiffState,
    #[cfg_attr(not(all(ui, feature = "desktop")), allow(dead_code))]
    pub(crate) location: Signal<vmux_api::page_location::PageLocationUiState>,
    #[cfg_attr(not(all(ui, feature = "desktop")), allow(dead_code))]
    pub(crate) active_branch_file: Signal<String>,
    repository_request_sequence: Signal<u64>,
    handled_selection_reveal: Signal<u64>,
}

impl GitPageState {
    pub(crate) fn use_state() -> Self {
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

    pub(crate) fn request_repository(mut self, mut request: GitRepositoryRequest) {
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
pub(crate) struct GitDiffState {
    pub(crate) viewport: Signal<Option<GitDiffViewport>>,
    pub(crate) rows: Signal<Vec<GitDiffRow>>,
    pub(crate) rows_from: Signal<Option<u32>>,
    pub(crate) loading: Signal<bool>,
    update_cursor: Signal<DiffUpdateCursor>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DiffUpdateCursor {
    consumed: usize,
    generation: u64,
    revision: u64,
}

impl DiffUpdateCursor {
    pub(crate) fn start(self, updates: &[GitDiffAppend]) -> usize {
        if self.consumed == 0 || self.consumed > updates.len() {
            return 0;
        }
        let previous = &updates[self.consumed - 1].viewport;
        if previous.generation == self.generation && previous.revision == self.revision {
            return self.consumed;
        }
        0
    }

    pub(crate) fn capture(&mut self, updates: &[GitDiffAppend]) {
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

    fn synchronize(mut self, snapshot: &GitPageSnapshot) {
        if *self.loading.peek() != snapshot.diff_loading {
            self.loading.set(snapshot.diff_loading);
        }
        if !Self::replaces(self.viewport.peek().as_ref(), &self.rows.peek(), snapshot) {
            return;
        }
        let preserve = self
            .viewport
            .peek()
            .as_ref()
            .zip(snapshot.diff_viewport.as_ref())
            .is_some_and(|(cur, inc)| {
                cur.generation == inc.generation && cur.first_line == inc.first_line
            });
        if preserve {
            ScrollRetention::preserve_next_render();
        }
        self.viewport.set(snapshot.diff_viewport.clone());
        self.rows.set(snapshot.diff_rows.clone());
        self.rows_from.set(None);
        self.update_cursor.set(DiffUpdateCursor::default());
    }

    pub(crate) fn replaces(
        current: Option<&GitDiffViewport>,
        current_rows: &[GitDiffRow],
        snapshot: &GitPageSnapshot,
    ) -> bool {
        match (current, snapshot.diff_viewport.as_ref()) {
            (None, None) => false,
            (None, Some(_)) | (Some(_), None) => true,
            (Some(cur), Some(inc)) => {
                inc.generation != cur.generation
                    || inc.first_line != cur.first_line
                    || (inc.revision >= cur.revision
                        && (inc != cur || snapshot.diff_rows != current_rows))
            }
        }
    }

    fn append_new(mut self, updates: &[GitDiffAppend]) {
        let start = self.update_cursor.peek().start(updates);
        if start >= updates.len() {
            return;
        }
        let rows_from = {
            let mut viewport = self.viewport.write();
            let mut rows = self.rows.write();
            Self::append_all_to(&mut viewport, &mut rows, &updates[start..])
        };
        self.update_cursor.write().capture(updates);
        if let Some(rows_from) = rows_from {
            self.rows_from.set(Some(rows_from));
            ScrollRetention::preserve_next_render();
            self.loading.set(false);
        }
    }

    pub(crate) fn append_all_to(
        viewport: &mut Option<GitDiffViewport>,
        rows: &mut Vec<GitDiffRow>,
        updates: &[GitDiffAppend],
    ) -> Option<u32> {
        let mut rows_from = None;
        for update in updates {
            if let Some(changed) = Self::append_to(viewport, rows, update) {
                rows_from = Some(rows_from.map_or(changed, |cur: u32| cur.min(changed)));
            }
        }
        rows_from
    }

    pub(crate) fn append_to(
        viewport: &mut Option<GitDiffViewport>,
        rows: &mut Vec<GitDiffRow>,
        update: &GitDiffAppend,
    ) -> Option<u32> {
        if !viewport.as_mut()?.append(&update.viewport) {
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
