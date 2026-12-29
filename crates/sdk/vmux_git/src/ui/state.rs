use std::mem;

use dioxus::prelude::*;
#[cfg(feature = "ui")]
use vmux_api::page_location::PageLocationUiState;
use vmux_ui::hooks::{UiStateBinding, send, use_versioned_effect};
use vmux_ui::scroll::{ScrollIntoView, ScrollRetention};

use crate::event::{GitDiffRow, GitDiffViewport, RepositoryRequest};
use crate::state::{DiffAppend, PageControllerState, PageSnapshot, Projects, RepositoryUiState};

#[derive(Clone, Copy)]
pub struct PageState {
    root: Signal<RepositoryUiState>,
    pub snapshot: Memo<PageSnapshot>,
    pub controller: Memo<PageControllerState>,
    pub projects: Memo<Projects>,
    pub diff: DiffState,
    #[cfg(feature = "ui")]
    pub location: Signal<PageLocationUiState>,
    #[cfg(feature = "ui")]
    pub active_branch_file: Signal<String>,
    repository_request_sequence: Signal<u64>,
}

impl PageState {
    pub fn use_state() -> Self {
        let binding = UiStateBinding::<RepositoryUiState>::use_context();
        let mut root = binding.state;
        let diff = DiffState {
            viewport: use_signal(move || root.peek().snapshot.diff_viewport.clone()),
            rows: use_signal(move || root.peek().snapshot.diff_rows.clone()),
            rows_from: use_signal(|| None),
            loading: use_signal(move || root.peek().snapshot.diff_loading),
            update_cursor: use_signal(DiffUpdateCursor::default),
        };
        let state = Self {
            root,
            snapshot: binding.use_selector(|state| state.snapshot.clone()),
            controller: binding.use_selector(|state| state.controller.clone()),
            projects: binding.use_selector(|state| state.projects.clone()),
            diff,
            #[cfg(feature = "ui")]
            location: UiStateBinding::<PageLocationUiState>::use_context().state,
            #[cfg(feature = "ui")]
            active_branch_file: use_signal(String::new),
            repository_request_sequence: use_signal(|| 0),
        };
        use_effect(move || {
            let snapshot = root.read().snapshot.clone();
            let mut diff = state.diff;
            if *diff.loading.peek() != snapshot.diff_loading {
                diff.loading.set(snapshot.diff_loading);
            }
            if DiffState::replaces(diff.viewport.peek().as_ref(), &diff.rows.peek(), &snapshot) {
                let preserve = diff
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
                diff.viewport.set(snapshot.diff_viewport.clone());
                diff.rows.set(snapshot.diff_rows.clone());
                diff.rows_from.set(None);
                diff.update_cursor.set(DiffUpdateCursor::default());
            }
            let updates = if root.read().diff_updates.is_empty() {
                Vec::new()
            } else {
                mem::take(&mut root.write().diff_updates)
            };
            let start = diff.update_cursor.peek().start(&updates);
            if start < updates.len() {
                let rows_from = {
                    let mut viewport = diff.viewport.write();
                    let mut rows = diff.rows.write();
                    DiffState::append_all_to(&mut viewport, &mut rows, &updates[start..])
                };
                diff.update_cursor.write().capture(&updates);
                if let Some(rows_from) = rows_from {
                    diff.rows_from.set(Some(rows_from));
                    ScrollRetention::preserve_next_render();
                    diff.loading.set(false);
                }
            }
        });
        use_versioned_effect(
            move || {
                let root = root.read();
                let request = root.selection_reveal.as_ref()?;
                Some((request.revision, request.id.clone()))
            },
            move |id| {
                ScrollIntoView::nearest(&id);
            },
        );
        state
    }

    pub fn request_repository(mut self, mut request: RepositoryRequest) {
        let retained = self.root.peek().snapshot.repository_request_id;
        let request_id = (*self.repository_request_sequence.peek())
            .max(retained)
            .wrapping_add(1)
            .max(1);
        request.request_id = request_id;
        self.repository_request_sequence.set(request_id);
        let _ = send(&request);
    }
}

#[derive(Clone, Copy)]
pub struct DiffState {
    pub viewport: Signal<Option<GitDiffViewport>>,
    pub rows: Signal<Vec<GitDiffRow>>,
    pub rows_from: Signal<Option<u32>>,
    pub loading: Signal<bool>,
    update_cursor: Signal<DiffUpdateCursor>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DiffUpdateCursor {
    consumed: usize,
    generation: u64,
    revision: u64,
}

impl DiffUpdateCursor {
    pub(crate) fn start(self, updates: &[DiffAppend]) -> usize {
        if self.consumed == 0 || self.consumed > updates.len() {
            return 0;
        }
        let previous = &updates[self.consumed - 1].viewport;
        if previous.generation == self.generation && previous.revision == self.revision {
            return self.consumed;
        }
        0
    }

    pub(crate) fn capture(&mut self, updates: &[DiffAppend]) {
        let Some(last) = updates.last() else {
            *self = Self::default();
            return;
        };
        self.consumed = updates.len();
        self.generation = last.viewport.generation;
        self.revision = last.viewport.revision;
    }
}

impl DiffState {
    pub(crate) fn replaces(
        current: Option<&GitDiffViewport>,
        current_rows: &[GitDiffRow],
        snapshot: &PageSnapshot,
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

    pub(crate) fn append_all_to(
        viewport: &mut Option<GitDiffViewport>,
        rows: &mut Vec<GitDiffRow>,
        updates: &[DiffAppend],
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
        update: &DiffAppend,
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
