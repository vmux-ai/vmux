use std::mem;
use std::ops::Range;

use dioxus::prelude::*;
use vmux_api::git::GitDiffAppend;
#[cfg(feature = "ui")]
use vmux_api::page_location::PageLocationUiState;
use vmux_ui::hooks::{UiStateBinding, send, use_ui_selector, use_versioned_effect};
use vmux_ui::transport::HostEffect;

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

impl From<()> for PageState {
    fn from((): ()) -> Self {
        let binding = use_context::<UiStateBinding<RepositoryUiState>>();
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
            snapshot: use_ui_selector(binding, |state| state.snapshot.clone()),
            controller: use_ui_selector(binding, |state| state.controller.clone()),
            projects: use_ui_selector(binding, |state| state.projects.clone()),
            diff,
            #[cfg(feature = "ui")]
            location: use_context::<UiStateBinding<PageLocationUiState>>().state,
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
            let (replaces, preserve) = match (
                diff.viewport.peek().as_ref(),
                snapshot.diff_viewport.as_ref(),
            ) {
                (None, None) => (false, false),
                (None, Some(_)) | (Some(_), None) => (true, false),
                (Some(cur), Some(inc)) => {
                    let same = cur.generation == inc.generation && cur.first_line == inc.first_line;
                    let changed = inc.revision >= cur.revision
                        && (inc != cur || snapshot.diff_rows != *diff.rows.peek());
                    (!same || changed, same)
                }
            };
            if replaces {
                if preserve {
                    let _ = bool::from(HostEffect::PreserveScroll);
                }
                diff.viewport.set(snapshot.diff_viewport.clone());
                diff.rows.set(snapshot.diff_rows.clone());
                diff.rows_from.set(None);
                diff.update_cursor.set(DiffUpdateCursor::default());
            }
            let has_updates = !root.read().diff_updates.is_empty();
            let updates = if has_updates {
                mem::take(&mut root.write().diff_updates)
            } else {
                Vec::new()
            };
            let next = DiffUpdateCursor::from((
                *diff.update_cursor.peek(),
                &mut *diff.viewport.write(),
                &mut *diff.rows.write(),
                updates.as_slice(),
            ));
            diff.update_cursor.set(next);
            if let Some(rows_from) = next.rows_from {
                diff.rows_from.set(Some(rows_from));
                let _ = bool::from(HostEffect::PreserveScroll);
                diff.loading.set(false);
            }
        });
        use_versioned_effect(
            move || {
                let root = root.read();
                let request = root.selection_reveal.as_ref()?;
                Some((request.revision, request.id.clone()))
            },
            move |id| {
                let _ = bool::from(HostEffect::ScrollIntoView { element: id });
            },
        );
        state
    }
}

pub struct RepositoryRequested;

impl From<(PageState, RepositoryRequest)> for RepositoryRequested {
    fn from((mut state, mut request): (PageState, RepositoryRequest)) -> Self {
        let retained = state.root.peek().snapshot.repository_request_id;
        let request_id = (*state.repository_request_sequence.peek())
            .max(retained)
            .wrapping_add(1)
            .max(1);
        request.request_id = request_id;
        state.repository_request_sequence.set(request_id);
        let _ = send(&request);
        Self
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
    rows_from: Option<u32>,
}

impl
    From<(
        Self,
        &mut Option<GitDiffViewport>,
        &mut Vec<GitDiffRow>,
        &[DiffAppend],
    )> for DiffUpdateCursor
{
    fn from(
        (cursor, viewport, rows, updates): (
            Self,
            &mut Option<GitDiffViewport>,
            &mut Vec<GitDiffRow>,
            &[DiffAppend],
        ),
    ) -> Self {
        let start = if cursor.consumed > 0
            && cursor.consumed <= updates.len()
            && updates[cursor.consumed - 1].viewport.generation == cursor.generation
            && updates[cursor.consumed - 1].viewport.revision == cursor.revision
        {
            cursor.consumed
        } else {
            0
        };
        if start >= updates.len() {
            return Self {
                rows_from: None,
                ..cursor
            };
        }
        let mut rows_from: Option<u32> = None;
        for update in &updates[start..] {
            if viewport
                .as_mut()
                .is_some_and(|vp| bool::from(GitDiffAppend(vp, &update.viewport)))
            {
                let keep = rows.partition_point(|row| Range::from(*row).end <= update.rows_from);
                rows.truncate(keep);
                rows.extend(update.rows.iter().copied());
                rows_from =
                    Some(rows_from.map_or(update.rows_from, |cur| cur.min(update.rows_from)));
            }
        }
        let Some(last) = updates.last() else {
            return Self::default();
        };
        Self {
            consumed: updates.len(),
            generation: last.viewport.generation,
            revision: last.viewport.revision,
            rows_from,
        }
    }
}

#[cfg(test)]
mod tests;
