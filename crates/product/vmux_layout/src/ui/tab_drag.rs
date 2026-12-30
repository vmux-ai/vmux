use std::fmt;
use std::rc::Rc;

use dioxus::prelude::dioxus_elements::events::{
    onpointercancel, onpointerleave, onpointermove, onpointerup,
};
use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;

use crate::event::{TabDropPlacement, TabReorderRequest};

#[derive(Clone, PartialEq)]
pub(super) struct TabDragState {
    pub(super) source_id: String,
    pub(super) source_index: usize,
    pub(super) target_index: usize,
    pub(super) order: Vec<String>,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
    pub(super) current_x: f64,
    pub(super) active: bool,
}

#[derive(Clone, PartialEq)]
pub(super) struct TabClickBlock {
    pub(super) source_id: String,
    pub(super) target_id: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct TabDragVisual {
    offset_x: f64,
    source: bool,
    pub(super) active: bool,
}

pub(super) const TAB_METRICS_STYLE: &str = "--tab-width:208px;--tab-gap:4px;";
const TAB_WIDTH_PX: f64 = 208.0;
const TAB_GAP_PX: f64 = 4.0;
const TAB_STEP_PX: f64 = TAB_WIDTH_PX + TAB_GAP_PX;

impl From<(TabDragState, f64)> for TabDragState {
    fn from((mut state, current_x): (TabDragState, f64)) -> Self {
        state.current_x = current_x;
        let slots = ((state.current_x - state.start_x) / TAB_STEP_PX).round() as isize;
        let last = state.order.len().saturating_sub(1) as isize;
        state.target_index = (state.source_index as isize + slots).clamp(0, last) as usize;
        state
    }
}

impl From<(Option<&TabDragState>, &str, usize)> for TabDragVisual {
    fn from((state, tab_id, index): (Option<&TabDragState>, &str, usize)) -> Self {
        let Some(state) = state.filter(|state| state.active) else {
            return Self::default();
        };
        let offset_x = if index == state.source_index {
            let min = -(state.source_index as f64) * TAB_STEP_PX;
            let max = state.order.len().saturating_sub(state.source_index + 1) as f64 * TAB_STEP_PX;
            (state.current_x - state.start_x).clamp(min, max)
        } else if state.source_index < state.target_index
            && index > state.source_index
            && index <= state.target_index
        {
            -TAB_STEP_PX
        } else if state.target_index < state.source_index
            && index >= state.target_index
            && index < state.source_index
        {
            TAB_STEP_PX
        } else {
            0.0
        };
        Self {
            offset_x,
            source: state.source_id == tab_id,
            active: true,
        }
    }
}

impl fmt::Display for TabDragVisual {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.active || (!self.source && self.offset_x.abs() < f64::EPSILON) {
            return f.write_str("transform:none;z-index:auto;pointer-events:auto;transition:none;");
        }
        if self.source {
            return write!(
                f,
                "transform:translate3d({}px,0,0);z-index:20;pointer-events:none;transition:none;",
                self.offset_x
            );
        }
        write!(
            f,
            "transform:translate3d({}px,0,0);z-index:auto;pointer-events:auto;transition:transform {}ms ease-out;",
            self.offset_x,
            vmux_ui::motion::Motion::FEEDBACK_MS
        )
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct PendingSelection {
    pub(super) id: String,
    pub(super) previous: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TabDrag {
    pub(super) state: Signal<Option<Rc<TabDragState>>>,
    pub(super) click_block: Signal<Option<TabClickBlock>>,
    pub(super) order: Memo<Vec<String>>,
    pub(super) active: Memo<Option<String>>,
    pub(super) selection: Signal<Option<PendingSelection>>,
}

pub(crate) fn use_tab_drag(
    order: Memo<Vec<String>>,
    active: Memo<Option<String>>,
) -> (TabDrag, Vec<Attribute>) {
    let mut selection = use_signal(|| None::<PendingSelection>);
    use_effect(move || {
        let active = active();
        let order = order();
        if selection.peek().as_ref().is_some_and(|pending| {
            active.as_deref() == Some(pending.id.as_str())
                || active.as_deref() != pending.previous.as_deref()
                || !order.contains(&pending.id)
        }) {
            selection.set(None);
        }
    });
    let drag = TabDrag {
        state: use_signal(|| None::<Rc<TabDragState>>),
        click_block: use_signal(|| None),
        order,
        active,
        selection,
    };
    let listeners = if drag.state.read().is_none() {
        Vec::new()
    } else {
        let (mut advance, mut finish, mut block_sig, mut cancel, mut leave) = (
            drag.state,
            drag.state,
            drag.click_block,
            drag.state,
            drag.state,
        );
        vec![
            onpointermove(move |event: Event<PointerData>| {
                let Some(state) = advance().as_deref().cloned() else {
                    return;
                };
                let point = event.client_coordinates();
                let (dx, dy) = (point.x - state.start_x, point.y - state.start_y);
                let mut state = TabDragState::from((state, point.x));
                if !state.active && dx * dx + dy * dy < 16.0 {
                    return;
                }
                state.active = true;
                advance.set(Some(Rc::new(state)));
            }),
            onpointerup(move |event: Event<PointerData>| {
                let Some(state) = finish() else { return };
                if !state.active {
                    finish.set(None);
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                let target_id = state
                    .order
                    .get(state.target_index)
                    .cloned()
                    .unwrap_or_else(|| state.source_id.clone());
                if state.source_index != state.target_index {
                    let drop_placement = if state.target_index < state.source_index {
                        TabDropPlacement::Before
                    } else {
                        TabDropPlacement::After
                    };
                    let _ = send(&TabReorderRequest {
                        tab_id: state.source_id.clone(),
                        target_tab_id: target_id.clone(),
                        drop_placement,
                    });
                }
                let block = TabClickBlock {
                    source_id: state.source_id.clone(),
                    target_id,
                };
                block_sig.set(Some(block.clone()));
                finish.set(None);
                spawn(async move {
                    Platform::sleep(100).await;
                    if block_sig() == Some(block) {
                        block_sig.set(None);
                    }
                });
            }),
            onpointercancel(move |_| cancel.set(None)),
            onpointerleave(move |_| leave.set(None)),
        ]
    };
    (drag, listeners)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_shifts_tabs_between_source_and_target() {
        let state = TabDragState::from((
            TabDragState {
                source_id: "a".into(),
                source_index: 0,
                target_index: 0,
                order: vec!["a".into(), "b".into(), "c".into(), "d".into()],
                start_x: 100.0,
                start_y: 0.0,
                current_x: 100.0,
                active: true,
            },
            100.0 + TAB_STEP_PX * 2.1,
        ));

        assert_eq!(state.target_index, 2);
        assert_eq!(
            TabDragVisual::from((Some(&state), "b", 1)).offset_x,
            -TAB_STEP_PX
        );
        assert_eq!(
            TabDragVisual::from((Some(&state), "c", 2)).offset_x,
            -TAB_STEP_PX
        );
        assert_eq!(TabDragVisual::from((Some(&state), "d", 3)).offset_x, 0.0);
    }

    #[test]
    fn drag_clamps_to_available_slots() {
        let state = TabDragState::from((
            TabDragState {
                source_id: "c".into(),
                source_index: 2,
                target_index: 2,
                order: vec!["a".into(), "b".into(), "c".into()],
                start_x: 100.0,
                start_y: 0.0,
                current_x: 100.0,
                active: true,
            },
            -1000.0,
        ));

        assert_eq!(state.target_index, 0);
        assert_eq!(
            TabDragVisual::from((Some(&state), "a", 0)).offset_x,
            TAB_STEP_PX
        );
        assert_eq!(
            TabDragVisual::from((Some(&state), "b", 1)).offset_x,
            TAB_STEP_PX
        );
        assert_eq!(
            TabDragVisual::from((Some(&state), "c", 2)).offset_x,
            -TAB_STEP_PX * 2.0
        );
    }
}
