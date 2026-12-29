use std::collections::{HashMap, HashSet};

use crate::event::{
    ManagerCategorySelected, ManagerFilterRemoved, ManagerModeChanged, ManagerQueryChanged,
    ManagerSelectionChanged, ManagerSelectionCleared,
};
use crate::state::ManagerUiState;
use dioxus::prelude::*;
use vmux_session::SessionSummary;
use vmux_ui::components::manager::ManagerView;
use vmux_ui::hooks::send;
use vmux_ui::navigation::{NavigationGesture, PageNavigation};

use crate::SessionId;
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted, SessionsStageChange};
use crate::route::Route;

use super::manager_model::{ArchiveTarget, DeleteTarget, SessionFilterStep, StageTarget};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionFilterPicker {
    pub(super) filter_step: Signal<SessionFilterStep>,
    pub(super) filter_value: Signal<String>,
}

impl SessionFilterPicker {
    pub fn use_state() -> Self {
        Self {
            filter_step: use_signal(|| SessionFilterStep::Field),
            filter_value: use_signal(String::new),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionControls(pub Signal<ManagerUiState>);

impl SessionControls {
    pub fn view(self) -> ManagerView {
        if self.0.read().grid {
            ManagerView::Grid
        } else {
            ManagerView::List
        }
    }

    pub fn set_query(self, query: String) {
        let _ = send(&ManagerQueryChanged { query });
    }

    pub fn set_view(self, view: ManagerView) {
        let _ = send(&ManagerModeChanged {
            grid: view == ManagerView::Grid,
        });
    }

    pub fn remove_filter(self, index: usize) {
        let Some(id) = self.0.read().filter_ids.get(index).copied() else {
            return;
        };
        let _ = send(&ManagerFilterRemoved { id });
    }

    pub fn select_stage(self, stage: Option<String>) {
        let _ = send(&ManagerCategorySelected {
            stage,
            archived: false,
        });
    }

    pub fn archived(self) {
        let _ = send(&ManagerCategorySelected {
            stage: None,
            archived: true,
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct SessionMutations {
    state: Option<Signal<ManagerUiState>>,
    optimistic_archived: Option<Signal<HashMap<String, bool>>>,
    optimistic_leaving: Option<Signal<HashSet<String>>>,
}

impl SessionMutations {
    pub fn new(
        state: Signal<ManagerUiState>,
        optimistic_archived: Signal<HashMap<String, bool>>,
        optimistic_leaving: Signal<HashSet<String>>,
    ) -> Self {
        Self {
            state: Some(state),
            optimistic_archived: Some(optimistic_archived),
            optimistic_leaving: Some(optimistic_leaving),
        }
    }

    pub fn collection() -> Self {
        Self {
            state: None,
            optimistic_archived: None,
            optimistic_leaving: None,
        }
    }

    pub fn change(self, target: StageTarget, stage: String) {
        let _ = send(&SessionsStageChange {
            id: target.id,
            kind: target.kind,
            sid: target.sid,
            stage,
        });
    }

    pub fn set_archived(self, targets: Vec<ArchiveTarget>, archived: bool) {
        let ids = targets
            .into_iter()
            .map(|target| target.id)
            .collect::<Vec<_>>();
        if ids.len() > 1 {
            if let Some(mut pending) = self.optimistic_archived {
                let mut map = pending.write();
                for id in &ids {
                    map.insert(id.clone(), archived);
                }
            }
        } else if let Some(id) = ids.first()
            && let Some(mut leaving) = self.optimistic_leaving
        {
            leaving.write().insert(id.clone());
        }
        let _ = send(&SessionsArchive { ids, archived });
    }

    pub fn archive(self, targets: Vec<ArchiveTarget>) {
        self.set_archived(targets, true);
    }

    pub fn restore(self, targets: Vec<ArchiveTarget>) {
        self.set_archived(targets, false);
    }

    pub fn reconcile(self, snapshot: &ManagerUiState) {
        if let Some(mut pending) = self.optimistic_archived
            && !pending.peek().is_empty()
        {
            let mut next = pending.peek().clone();
            next.retain(|id, desired| {
                snapshot
                    .snapshot
                    .sessions
                    .iter()
                    .find(|session| session.id == *id)
                    .is_some_and(|session| {
                        (session.archived_at > 0) != *desired || snapshot.leaving_ids.contains(id)
                    })
            });
            if next != *pending.peek() {
                pending.set(next);
            }
        }
        if let Some(mut leaving) = self.optimistic_leaving
            && !leaving.peek().is_empty()
        {
            let mut next = leaving.peek().clone();
            next.retain(|id| {
                snapshot.visible_ids.contains(id) && !snapshot.leaving_ids.contains(id)
            });
            if next != *leaving.peek() {
                leaving.set(next);
            }
        }
    }

    pub fn apply_optimistic(self, presentation: &mut ManagerUiState) {
        let Some(pending) = self.optimistic_archived else {
            return;
        };
        let overrides = pending.read();
        if overrides.is_empty() {
            return;
        }
        let mut hidden = HashSet::new();
        let mut archived_delta: isize = 0;
        for (id, &desired) in overrides.iter() {
            let current_archived = presentation
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == *id)
                .map(|session| session.archived_at > 0);
            if let Some(current_archived) = current_archived
                && current_archived != desired
            {
                archived_delta += if desired { 1 } else { -1 };
            }
            if (!presentation.selected_archived && desired)
                || (presentation.selected_archived && !desired)
            {
                hidden.insert(id.as_str());
            }
        }
        presentation.archived_count = presentation
            .archived_count
            .saturating_add_signed(archived_delta);
        if hidden.is_empty() {
            return;
        }
        for group in &mut presentation.groups {
            group
                .sessions
                .retain(|session| !hidden.contains(session.id.as_str()));
        }
        for group in &mut presentation.category_groups {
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

    pub fn is_leaving(self, id: &str) -> bool {
        self.state
            .is_some_and(|state| state.read().leaving_ids.contains(id))
            || self
                .optimistic_leaving
                .is_some_and(|leaving| leaving.read().contains(id))
    }

    pub fn cleanup(self, target: DeleteTarget) {
        self.cleanup_many(vec![target]);
    }

    pub fn cleanup_many(self, targets: Vec<DeleteTarget>) {
        let _ = send(&SessionsCleanup {
            ids: targets.into_iter().map(|target| target.id).collect(),
        });
    }

    pub fn deleted_provider_count(self) -> usize {
        self.state.map_or(0, |state| state.read().restorable.len())
    }

    pub fn restore_deleted(self) {
        let Some(state) = self.state else {
            return;
        };
        let _ = send(&SessionsRestoreDeleted {
            sessions: state.read().restorable.clone(),
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SessionSelection(pub Signal<ManagerUiState>);

impl SessionSelection {
    pub fn visible(
        self,
        presentation: &crate::manager::ManagerPresentation,
    ) -> Vec<SessionSummary> {
        let selected_ids = self.ids();
        let mut selected = Vec::new();
        for session in &presentation.snapshot.sessions {
            if selected_ids.contains(&session.id) && presentation.visible_ids.contains(&session.id)
            {
                selected.push(session.clone());
            }
        }
        selected
    }

    pub fn ids(self) -> HashSet<String> {
        self.0.read().selected_ids.clone()
    }
    pub fn toggle(self, id: String, selected: bool) {
        let _ = send(&ManagerSelectionChanged { id, selected });
    }
    pub fn clear(self) {
        let _ = send(&ManagerSelectionCleared);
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

impl ResumeTarget {
    pub fn click(&self, event: &MouseEvent) {
        let gesture = NavigationGesture::from_mouse(event);
        if self.managed {
            PageNavigation::gesture(
                Route::Session(SessionId(self.id.clone())).url("vmux"),
                gesture,
            );
            return;
        }
        PageNavigation::gesture(
            Route::Provider {
                kind: self.kind.clone(),
                sid: self.sid.clone(),
            }
            .url("vmux"),
            gesture,
        );
    }
}
