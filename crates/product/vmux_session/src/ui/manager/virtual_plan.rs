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

impl
    From<(
        &[StageGroup],
        &HashSet<String>,
        &HashSet<String>,
        Option<usize>,
        &HashMap<String, usize>,
    )> for SessionListVirtualPlan
{
    fn from(
        (groups, collapsed, selected_ids, preview, preview_limits): (
            &[StageGroup],
            &HashSet<String>,
            &HashSet<String>,
            Option<usize>,
            &HashMap<String, usize>,
        ),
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
                    presentation: StageGroupPresentation::from((
                        &group.stage,
                        group.sessions.as_slice(),
                    )),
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
            let visible = match preview {
                Some(step) => preview_limits
                    .get(&group.stage.id)
                    .copied()
                    .unwrap_or(step.max(1))
                    .min(total),
                None => total,
            };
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
}

pub(super) struct SessionBoardVirtualPlan {
    pub visible_count: usize,
    pub pinned_indices: Vec<usize>,
}

impl From<(&[SessionSummary], &HashSet<String>, Option<usize>)> for SessionBoardVirtualPlan {
    fn from(
        (sessions, selected_ids, limit): (&[SessionSummary], &HashSet<String>, Option<usize>),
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
