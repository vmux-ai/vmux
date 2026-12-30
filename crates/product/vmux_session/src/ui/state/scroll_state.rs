use dioxus::html::ScrollBehavior;
use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::scroll::ScrollPreload;
use vmux_ui::transport::HostEffect;

use super::super::scroll;
use crate::event::{ChatHistoryMoreRequest, ChatViewportChanged};
use crate::state::ChatUiState;

pub(super) fn use_scroll_observation(
    root: Signal<ChatUiState>,
    session: Signal<String>,
    mut at_bottom: Signal<bool>,
    mut initial_follow: Signal<bool>,
    mut last_top: Signal<i32>,
) -> (Callback<(i32, i32, i32)>, Callback<ScrollEvent>) {
    let observe_scroll = use_callback(move |(top, distance, height): (i32, i32, i32)| {
        let (is_ready, placement_empty, items_empty, loaded_start) = {
            let state = root.peek();
            let is_ready = state.transcript_revision > 0
                && (session.peek().is_empty() || state.viewport.session == *session.peek());
            let placement_empty = !is_ready
                || state.snapshot.transcript_loading && state.snapshot.status != "errored";
            (
                is_ready,
                placement_empty,
                state.transcript.items.is_empty(),
                state.transcript.loaded_start,
            )
        };
        if height <= 0 || placement_empty || items_empty {
            return;
        }
        let previous = *last_top.peek();
        last_top.set(top);
        if bool::from(scroll::Observation {
            top,
            previous,
            distance,
            initial: *initial_follow.peek(),
        }) {
            if *initial_follow.peek() {
                initial_follow.set(false);
            }
            if *at_bottom.peek() {
                at_bottom.set(false);
            }
        }
        if *initial_follow.peek() {
            return;
        }
        if distance <= 1 && !*at_bottom.peek() {
            at_bottom.set(true);
        }
        if is_ready && !session.peek().is_empty() {
            let _ = send(&ChatViewportChanged {
                session: session.peek().clone(),
                viewport: crate::event::ChatViewport {
                    top: top.max(0),
                    loaded_start,
                    following: distance <= 1,
                },
            });
        }
    });
    let scrolled = use_callback(move |event: ScrollEvent| {
        if event.client_height() <= 0 {
            return;
        }
        let scroll_top = event.scroll_top();
        let top = scroll_top.round() as i32;
        let distance =
            (f64::from(event.scroll_height()) - scroll_top - f64::from(event.client_height()))
                .round()
                .max(0.0) as i32;
        observe_scroll.call((top, distance, event.client_height()));
        let preload_distance = event
            .client_height()
            .saturating_mul(ScrollPreload::HISTORY.viewports)
            .max(ScrollPreload::HISTORY.minimum);
        if event.scroll_top() <= f64::from(preload_distance) && !*initial_follow.peek() {
            let unavailable = {
                let state = root.peek();
                state.transcript.loading
                    || state.transcript.loaded_start == 0 && !state.transcript.has_older
            };
            if !unavailable {
                let _ = send(&ChatHistoryMoreRequest);
            }
        }
    });
    (observe_scroll, scrolled)
}

pub(super) fn use_scroll_controls(
    root: Signal<ChatUiState>,
    mut at_bottom: Signal<bool>,
    mut initial_follow: Signal<bool>,
    last_top: Signal<i32>,
) -> (Callback<String>, Callback<()>, Callback<()>, Callback<()>) {
    let note_scroll_input = use_callback(move |()| {
        if *initial_follow.peek() {
            initial_follow.set(false);
        }
    });
    let scroll_input = use_callback(move |()| {
        if *initial_follow.peek() {
            initial_follow.set(false);
        }
        let can_load_older = {
            let state = root.peek();
            state.transcript.loaded_start > 0 || state.transcript.has_older
        };
        if *last_top.peek() <= 0 && can_load_older {
            if *at_bottom.peek() {
                at_bottom.set(false);
            }
            let unavailable = {
                let state = root.peek();
                state.transcript.loading
                    || state.transcript.loaded_start == 0 && !state.transcript.has_older
            };
            if !unavailable {
                let _ = send(&ChatHistoryMoreRequest);
            }
        }
    });
    let reveal = use_callback(move |target: String| {
        if *initial_follow.peek() {
            initial_follow.set(false);
        }
        if *at_bottom.peek() {
            at_bottom.set(false);
        }
        let _ = bool::from(HostEffect::ScrollSection {
            container: "chat-scroll".into(),
            element: target,
            behavior: ScrollBehavior::Smooth,
        });
    });
    let jump_to_bottom = use_callback(move |()| {
        initial_follow.set(false);
        at_bottom.set(true);
        let _ = bool::from(HostEffect::ScrollSection {
            container: "chat-scroll".into(),
            element: "chat-bottom".into(),
            behavior: ScrollBehavior::Smooth,
        });
    });
    (reveal, note_scroll_input, scroll_input, jump_to_bottom)
}
