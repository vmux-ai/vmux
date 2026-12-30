use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ui::components::virtual_list::{
    VirtualList, VirtualListRow, VirtualRange, VirtualScrollAlign,
};

use super::super::conversation::{Section, Turn};
use super::super::state::Chat;

pub(super) const TRANSCRIPT_TURN_HEIGHT: f64 = 160.0;
pub(super) const TRANSCRIPT_DEFAULT_VIEWPORT: f64 = 640.0;
pub(super) const TRANSCRIPT_OVERSCAN: usize = 6;
pub(super) const TRANSCRIPT_HISTORY_PRELOAD_TURNS: usize = 4;

#[derive(Default)]
pub(super) struct PrependTracker {
    initialized: bool,
    generation: u64,
    revision: u64,
    turn_count: usize,
    last_delta: Option<(u64, usize)>,
}

#[cfg(test)]
impl PrependTracker {
    pub(super) fn observe(
        &mut self,
        generation: u64,
        prepend_revision: u64,
        turn_count: usize,
    ) -> Option<(u64, usize)> {
        if !self.initialized || self.generation != generation {
            self.initialized = true;
            self.generation = generation;
            self.revision = prepend_revision;
            self.turn_count = turn_count;
            self.last_delta = None;
            return None;
        }
        if prepend_revision > self.revision {
            let delta = turn_count.saturating_sub(self.turn_count);
            self.revision = prepend_revision;
            self.turn_count = turn_count;
            if delta > 0 {
                self.last_delta = Some((prepend_revision, delta));
            }
        } else {
            self.turn_count = turn_count;
        }
        self.last_delta
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TranscriptVirtualPlan {
    pub pinned_indices: Vec<usize>,
    pub scroll_to_index: Option<usize>,
    pub scroll_align: VirtualScrollAlign,
}

impl From<(usize, bool, Option<usize>)> for TranscriptVirtualPlan {
    fn from((turn_count, at_bottom, jump_target): (usize, bool, Option<usize>)) -> Self {
        let mut pinned_indices = Vec::new();
        if turn_count > 0 {
            pinned_indices.push(turn_count - 1);
        }
        let target = jump_target.filter(|&index| index < turn_count);
        if let Some(index) = target
            && !pinned_indices.contains(&index)
        {
            pinned_indices.push(index);
        }
        let (scroll_to_index, scroll_align) = if let Some(index) = target {
            (Some(index), VirtualScrollAlign::Start)
        } else if at_bottom && turn_count > 0 {
            (Some(turn_count - 1), VirtualScrollAlign::End)
        } else {
            (None, VirtualScrollAlign::Auto)
        };
        Self {
            pinned_indices,
            scroll_to_index,
            scroll_align,
        }
    }
}

#[cfg(test)]
impl TranscriptVirtualPlan {
    pub(super) fn compute(turn_count: usize, at_bottom: bool, jump_target: Option<usize>) -> Self {
        Self::from((turn_count, at_bottom, jump_target))
    }
}

#[component]
pub(super) fn TranscriptTurnList(
    turns: Vec<Turn>,
    latest_index: usize,
    chat: Chat,
    generation: u64,
    prepend_revision: u64,
    loaded_start: u32,
    has_older: bool,
    history_loading: bool,
    at_bottom: bool,
    jump_target: Option<usize>,
    #[props(default)] header: Option<Element>,
    #[props(default)] footer: Option<Element>,
    #[props(default = TRANSCRIPT_DEFAULT_VIEWPORT)] viewport_height: f64,
) -> Element {
    let prepend_tracker = use_hook(|| Rc::new(RefCell::new(PrependTracker::default())));
    let turn_count = turns.len();
    let prepend_delta = {
        let mut tracker = prepend_tracker.borrow_mut();
        if !tracker.initialized || tracker.generation != generation {
            tracker.initialized = true;
            tracker.generation = generation;
            tracker.revision = prepend_revision;
            tracker.turn_count = turn_count;
            tracker.last_delta = None;
            None
        } else {
            if prepend_revision > tracker.revision {
                let delta = turn_count.saturating_sub(tracker.turn_count);
                tracker.revision = prepend_revision;
                tracker.turn_count = turn_count;
                if delta > 0 {
                    tracker.last_delta = Some((prepend_revision, delta));
                }
            } else {
                tracker.turn_count = turn_count;
            }
            tracker.last_delta
        }
    };
    let plan = TranscriptVirtualPlan::from((turn_count, at_bottom, jump_target));
    let can_load_older = (loaded_start > 0 || has_older) && !history_loading;

    rsx! {
        VirtualList {
            id: "chat-transcript-virtual-list".to_string(),
            role: "log".to_string(),
            item_role: "listitem".to_string(),
            class: "min-h-0 flex-1 max-h-none! w-full".to_string(),
            item_count: turn_count,
            item_height: TRANSCRIPT_TURN_HEIGHT,
            viewport_height,
            overscan: TRANSCRIPT_OVERSCAN,
            measure_dynamic: true,
            pinned_indices: plan.pinned_indices,
            scroll_to_index: plan.scroll_to_index,
            scroll_align: plan.scroll_align,
            prepend_delta,
            header,
            footer,
            on_range_change: move |range: VirtualRange| {
                if can_load_older && range.start <= TRANSCRIPT_HISTORY_PRELOAD_TURNS {
                    chat.transcript.request_history.call(());
                }
            },
            render_row: move |vrow: VirtualListRow| {
                let Some(turn) = turns.get(vrow.index).cloned() else {
                    return rsx! {};
                };
                rsx! {
                    div { class: "pb-5",
                        Section {
                            key: "{turn.key}",
                            turn,
                            latest_index,
                            latest_turn: turn_count > 1 && vrow.index + 1 == turn_count,
                            chat,
                        }
                    }
                }
            },
        }
    }
}
