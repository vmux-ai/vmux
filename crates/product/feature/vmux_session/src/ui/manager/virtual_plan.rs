use std::collections::{HashMap, HashSet};

use vmux_session::{SessionSummary, StageSummary};

use super::super::manager_model::{StageGroup, StageGroupPresentation};

pub(super) const SESSION_HEADER_HEIGHT: f64 = 36.0;
pub(super) const SESSION_LIST_ROW_HEIGHT: f64 = 48.0;
pub(super) const SESSION_MORE_ROW_HEIGHT: f64 = 36.0;
pub(super) const SESSION_BOARD_CARD_HEIGHT: f64 = 120.0;
pub(super) const SESSION_DEFAULT_VIEWPORT: f64 = 640.0;
pub(super) const SESSION_OVERSCAN: usize = 6;
pub(super) const SESSION_BOARD_OVERSCAN: usize = 4;

#[derive(Clone, PartialEq)]
pub(super) struct SessionGroupHeaderRow {
    pub stage: StageSummary,
    pub presentation: StageGroupPresentation,
    pub total: usize,
    pub collapsed: bool,
}

#[derive(Clone, PartialEq)]
pub(super) struct SessionItemRow {
    pub stage: String,
    pub session: SessionSummary,
}

#[derive(Clone, PartialEq)]
pub(super) struct SessionShowMoreRow {
    pub stage: String,
    pub remaining: usize,
}

#[derive(Clone, PartialEq)]
pub(super) struct SessionListRow {
    pub header: Option<SessionGroupHeaderRow>,
    pub item: Option<SessionItemRow>,
    pub show_more: Option<SessionShowMoreRow>,
}

pub(super) struct SessionListVirtualPlan {
    pub rows: Vec<SessionListRow>,
    pub measured_heights: Vec<Option<f64>>,
    pub sticky_indices: Vec<usize>,
    pub pinned_indices: Vec<usize>,
}

impl SessionListVirtualPlan {
    pub(super) fn build(
        groups: &[StageGroup],
        collapsed: &HashSet<String>,
        selected_ids: &HashSet<String>,
        preview: Option<usize>,
        preview_limits: &HashMap<String, usize>,
    ) -> Self {
        let mut rows = Vec::new();
        let mut measured_heights = Vec::new();
        let mut sticky_indices = Vec::new();
        let mut pinned_indices = Vec::new();
        for group in groups {
            if group.sessions.is_empty() {
                continue;
            }
            let is_collapsed = collapsed.contains(&group.stage.id);
            let total = group.sessions.len();
            sticky_indices.push(rows.len());
            rows.push(SessionListRow {
                header: Some(SessionGroupHeaderRow {
                    stage: group.stage.clone(),
                    presentation: StageGroupPresentation::new(&group.stage, &group.sessions),
                    total,
                    collapsed: is_collapsed,
                }),
                item: None,
                show_more: None,
            });
            measured_heights.push(Some(SESSION_HEADER_HEIGHT));
            if is_collapsed {
                continue;
            }
            let visible = Self::visible_count(total, &group.stage.id, preview, preview_limits);
            for session in group.sessions.iter().take(visible) {
                if selected_ids.contains(&session.id) {
                    pinned_indices.push(rows.len());
                }
                rows.push(SessionListRow {
                    header: None,
                    item: Some(SessionItemRow {
                        stage: group.stage.id.clone(),
                        session: session.clone(),
                    }),
                    show_more: None,
                });
                measured_heights.push(Some(SESSION_LIST_ROW_HEIGHT));
            }
            if visible < total {
                rows.push(SessionListRow {
                    header: None,
                    item: None,
                    show_more: Some(SessionShowMoreRow {
                        stage: group.stage.id.clone(),
                        remaining: total - visible,
                    }),
                });
                measured_heights.push(Some(SESSION_MORE_ROW_HEIGHT));
            }
        }
        Self {
            rows,
            measured_heights,
            sticky_indices,
            pinned_indices,
        }
    }

    pub(super) fn initial_collapsed(preview: Option<usize>) -> HashSet<String> {
        let mut collapsed = HashSet::new();
        if preview.is_some() {
            collapsed.insert("stale".to_string());
        }
        collapsed
    }

    pub(super) fn visible_count(
        total: usize,
        stage_id: &str,
        preview: Option<usize>,
        preview_limits: &HashMap<String, usize>,
    ) -> usize {
        let Some(step) = preview else {
            return total;
        };
        let step = step.max(1);
        preview_limits
            .get(stage_id)
            .copied()
            .unwrap_or(step)
            .min(total)
    }

    pub(super) fn next_preview_limit(
        current: usize,
        total: usize,
        preview: Option<usize>,
    ) -> usize {
        let step = preview.unwrap_or(1).max(1);
        current.saturating_add(step).min(total)
    }
}

pub(super) struct SessionBoardVirtualPlan {
    pub visible_count: usize,
    pub pinned_indices: Vec<usize>,
}

impl SessionBoardVirtualPlan {
    pub(super) fn build(
        sessions: &[SessionSummary],
        selected_ids: &HashSet<String>,
        limit: Option<usize>,
    ) -> Self {
        let visible_count = limit.map_or(sessions.len(), |cap| cap.min(sessions.len()));
        let mut pinned_indices = Vec::new();
        for (index, session) in sessions.iter().take(visible_count).enumerate() {
            if selected_ids.contains(&session.id) {
                pinned_indices.push(index);
            }
        }
        Self {
            visible_count,
            pinned_indices,
        }
    }
}

#[cfg(test)]
mod tests;
