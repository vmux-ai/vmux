use std::collections::{HashMap, HashSet};
use vmux_api::session::SessionRouteUrl;

use crate::event::{
    ManagerCategorySelected, ManagerFilterRemoved, ManagerModeChanged, ManagerQueryChanged,
};
use crate::state::ManagerUiState;
use dioxus::prelude::*;
use vmux_session::SessionSummary;
use vmux_ui::components::manager::ManagerView;
use vmux_ui::hooks::send;

use crate::SessionId;
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted};
use crate::route::Route;

use super::manager_model::{ArchiveTarget, DeleteTarget, SessionFilterStep};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionFilterPicker {
    pub(super) filter_step: Signal<SessionFilterStep>,
    pub(super) filter_value: Signal<String>,
}

pub(super) fn use_filter_picker() -> SessionFilterPicker {
    SessionFilterPicker {
        filter_step: use_signal(|| SessionFilterStep::Field),
        filter_value: use_signal(String::new),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionControls {
    pub(super) state: Signal<ManagerUiState>,
    pub(super) set_query: Callback<String>,
    pub(super) set_view: Callback<ManagerView>,
    pub(super) remove_filter: Callback<usize>,
    pub(super) select_stage: Callback<Option<String>>,
    pub(super) archived: Callback<()>,
}

pub(super) fn use_session_controls(state: Signal<ManagerUiState>) -> SessionControls {
    let set_query = use_callback(move |query: String| {
        let _ = send(&ManagerQueryChanged { query });
    });
    let set_view = use_callback(move |view: ManagerView| {
        let _ = send(&ManagerModeChanged {
            grid: view == ManagerView::Grid,
        });
    });
    let remove_filter = use_callback(move |index: usize| {
        let Some(id) = state.read().filter_ids.get(index).copied() else {
            return;
        };
        let _ = send(&ManagerFilterRemoved { id });
    });
    let select_stage = use_callback(move |stage: Option<String>| {
        let _ = send(&ManagerCategorySelected {
            stage,
            archived: false,
        });
    });
    let archived = use_callback(move |()| {
        let _ = send(&ManagerCategorySelected {
            stage: None,
            archived: true,
        });
    });
    SessionControls {
        state,
        set_query,
        set_view,
        remove_filter,
        select_stage,
        archived,
    }
}

impl From<SessionControls> for ManagerView {
    fn from(controls: SessionControls) -> Self {
        if controls.state.read().grid {
            Self::Grid
        } else {
            Self::List
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SessionMutations {
    pub(super) state: Option<Signal<ManagerUiState>>,
    pub(super) optimistic_archived: Option<Signal<HashMap<String, bool>>>,
    pub(super) optimistic_leaving: Option<Signal<HashSet<String>>>,
    pub(super) archive: Callback<Vec<ArchiveTarget>>,
    pub(super) restore: Callback<Vec<ArchiveTarget>>,
    pub(super) cleanup_many: Callback<Vec<DeleteTarget>>,
    pub(super) restore_deleted: Callback<()>,
}

pub(super) fn use_session_mutations(
    state: Option<Signal<ManagerUiState>>,
    optimistic_archived: Option<Signal<HashMap<String, bool>>>,
    optimistic_leaving: Option<Signal<HashSet<String>>>,
) -> SessionMutations {
    let archive = use_callback(move |targets: Vec<ArchiveTarget>| {
        let ids: Vec<_> = targets.into_iter().map(|target| target.id).collect();
        if ids.len() > 1 {
            if let Some(mut pending) = optimistic_archived {
                pending
                    .write()
                    .extend(ids.iter().map(|id| (id.clone(), true)));
            }
        } else if let Some(id) = ids.first()
            && let Some(mut leaving) = optimistic_leaving
        {
            leaving.write().insert(id.clone());
        }
        let _ = send(&SessionsArchive {
            ids,
            archived: true,
        });
    });
    let restore = use_callback(move |targets: Vec<ArchiveTarget>| {
        let ids: Vec<_> = targets.into_iter().map(|target| target.id).collect();
        if ids.len() > 1 {
            if let Some(mut pending) = optimistic_archived {
                pending
                    .write()
                    .extend(ids.iter().map(|id| (id.clone(), false)));
            }
        } else if let Some(id) = ids.first()
            && let Some(mut leaving) = optimistic_leaving
        {
            leaving.write().insert(id.clone());
        }
        let _ = send(&SessionsArchive {
            ids,
            archived: false,
        });
    });
    let cleanup_many = use_callback(move |targets: Vec<DeleteTarget>| {
        let _ = send(&SessionsCleanup {
            ids: targets.into_iter().map(|target| target.id).collect(),
        });
    });
    let restore_deleted = use_callback(move |()| {
        let Some(state) = state else {
            return;
        };
        let _ = send(&SessionsRestoreDeleted {
            sessions: state.read().restorable.clone(),
        });
    });
    SessionMutations {
        state,
        optimistic_archived,
        optimistic_leaving,
        archive,
        restore,
        cleanup_many,
        restore_deleted,
    }
}

impl From<SessionMutations> for usize {
    fn from(mutations: SessionMutations) -> Self {
        mutations
            .state
            .map_or(0, |state| state.read().restorable.len())
    }
}

pub(super) struct ReconcileMutations<'a> {
    pub(super) mutations: SessionMutations,
    pub(super) snapshot: &'a ManagerUiState,
}

impl From<ReconcileMutations<'_>> for () {
    fn from(input: ReconcileMutations<'_>) {
        if let Some(mut pending) = input.mutations.optimistic_archived
            && !pending.peek().is_empty()
        {
            let mut next = pending.peek().clone();
            next.retain(|id, desired| {
                input
                    .snapshot
                    .snapshot
                    .sessions
                    .iter()
                    .find(|session| session.id == *id)
                    .is_some_and(|session| {
                        (session.archived_at > 0) != *desired
                            || input.snapshot.leaving_ids.contains(id)
                    })
            });
            if next != *pending.peek() {
                pending.set(next);
            }
        }
        if let Some(mut leaving) = input.mutations.optimistic_leaving
            && !leaving.peek().is_empty()
        {
            let mut next = leaving.peek().clone();
            next.retain(|id| {
                input.snapshot.visible_ids.contains(id) && !input.snapshot.leaving_ids.contains(id)
            });
            if next != *leaving.peek() {
                leaving.set(next);
            }
        }
    }
}

pub(super) struct OptimisticPresentation<'a> {
    pub(super) mutations: SessionMutations,
    pub(super) presentation: &'a mut ManagerUiState,
}

impl From<OptimisticPresentation<'_>> for () {
    fn from(input: OptimisticPresentation<'_>) {
        let Some(pending) = input.mutations.optimistic_archived else {
            return;
        };
        let overrides = pending.read();
        if overrides.is_empty() {
            return;
        }
        let presentation = input.presentation;
        let mut hidden = HashSet::new();
        let mut archived_delta: isize = 0;
        for (id, &desired) in overrides.iter() {
            let current = presentation
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == *id)
                .map(|session| session.archived_at > 0);
            if current.is_some_and(|archived| archived != desired) {
                archived_delta += if desired { 1 } else { -1 };
            }
            if presentation.selected_archived != desired {
                hidden.insert(id.as_str());
            }
        }
        presentation.archived_count = presentation
            .archived_count
            .saturating_add_signed(archived_delta);
        if hidden.is_empty() {
            return;
        }
        for group in presentation
            .groups
            .iter_mut()
            .chain(&mut presentation.category_groups)
        {
            group
                .sessions
                .retain(|session| !hidden.contains(session.id.as_str()));
        }
        presentation
            .visible_ids
            .retain(|id| !hidden.contains(id.as_str()));
        presentation
            .selected_ids
            .retain(|id| !hidden.contains(id.as_str()));
        presentation
            .leaving_ids
            .retain(|id| !hidden.contains(id.as_str()));
        presentation.visible_sessions = !presentation.visible_ids.is_empty();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionSelection(pub Signal<ManagerUiState>);

pub(super) struct VisibleSelection<'a> {
    pub(super) selection: SessionSelection,
    pub(super) presentation: &'a crate::manager::ManagerPresentation,
}

impl From<VisibleSelection<'_>> for Vec<SessionSummary> {
    fn from(input: VisibleSelection<'_>) -> Self {
        let selected_ids = input.selection.0.read().selected_ids.clone();
        let mut selected = Self::new();
        for session in &input.presentation.snapshot.sessions {
            if selected_ids.contains(&session.id)
                && input.presentation.visible_ids.contains(&session.id)
            {
                selected.push(session.clone());
            }
        }
        selected
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct ResumeTarget {
    id: String,
    kind: String,
    sid: String,
    managed: bool,
}

impl From<&SessionSummary> for ResumeTarget {
    fn from(session: &SessionSummary) -> Self {
        Self {
            id: session.id.clone(),
            kind: session.kind.clone(),
            sid: session.sid.clone(),
            managed: session.managed,
        }
    }
}

impl From<&ResumeTarget> for String {
    fn from(target: &ResumeTarget) -> Self {
        if target.managed {
            return String::from(SessionRouteUrl(
                &Route::Session(SessionId(target.id.clone())),
                "vmux",
            ));
        }
        String::from(SessionRouteUrl(
            &Route::Provider {
                kind: target.kind.clone(),
                sid: target.sid.clone(),
            },
            "vmux",
        ))
    }
}
