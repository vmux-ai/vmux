use dioxus::prelude::*;
use vmux_ui::hooks::send;

use super::super::scroll;
use super::scroll_state::{use_scroll_controls, use_scroll_observation};
use crate::event::ChatHistoryMoreRequest;
use crate::state::ChatUiState;

#[derive(Clone, Copy, PartialEq)]
pub struct Transcript {
    pub(super) root: Signal<ChatUiState>,
    pub(in super::super) session: Signal<String>,
    pub at_bottom: Signal<bool>,
    pub initial_follow: Signal<bool>,
    pub(super) last_top: Signal<i32>,
    pub scroll_container: scroll::Container,
    pub(super) generation: Signal<u64>,
    pub ready: Memo<bool>,
    pub initial_scroll: Memo<String>,
    pub(in super::super) observe_scroll: Callback<(i32, i32, i32)>,
    pub(in super::super) scrolled: Callback<ScrollEvent>,
    pub(in super::super) follow: Callback<()>,
    pub(in super::super) reveal: Callback<String>,
    pub(in super::super) note_scroll_input: Callback<()>,
    pub(in super::super) scroll_input: Callback<()>,
    pub(in super::super) jump_to_bottom: Callback<()>,
    pub(in super::super) request_history: Callback<()>,
}

pub fn use_transcript(root: Signal<ChatUiState>, session: String) -> Transcript {
    let session = use_signal(move || session);
    let mut at_bottom = use_signal(|| true);
    let mut initial_follow = use_signal(|| true);
    let mut last_top = use_signal(|| 0);
    let scroll_container: scroll::Container = use_signal(|| None);
    let mut generation = use_signal(|| 0);
    let ready = use_memo(move || {
        let state = root.read();
        state.transcript_revision > 0
            && (session.peek().is_empty() || state.viewport.session == *session.peek())
    });
    let initial_scroll = use_memo(move || {
        let state = root.read();
        if !ready() || state.snapshot.transcript_loading && state.snapshot.status != "errored" {
            return String::new();
        }
        if let Some(position) = state.viewport.position
            && !position.following
        {
            return position.top.max(0).to_string();
        }
        "bottom".to_string()
    });
    let (observe_scroll, scrolled) =
        use_scroll_observation(root, session, at_bottom, initial_follow, last_top);
    let (reveal, note_scroll_input, scroll_input, jump_to_bottom) =
        use_scroll_controls(root, at_bottom, initial_follow, last_top);
    let follow = use_callback(move |()| {
        if !ready() || scroll_container.peek().is_none() {
            return;
        }
        let next_generation = root.read().transcript.generation;
        if next_generation != *generation.peek() {
            let first = *generation.peek() == 0;
            generation.set(next_generation);
            if first
                && let Some(position) = root.peek().viewport.position
                && !position.following
            {
                initial_follow.set(false);
                at_bottom.set(false);
                return;
            }
            if !first && !session.peek().is_empty() && !*at_bottom.peek() && !*initial_follow.peek()
            {
                return;
            }
            initial_follow.set(true);
            at_bottom.set(true);
            last_top.set(0);
        }
    });
    let request_history = use_callback(move |()| {
        if *initial_follow.peek() {
            return;
        }
        let unavailable = {
            let root = root.peek();
            root.transcript.loading
                || root.transcript.loaded_start == 0 && !root.transcript.has_older
        };
        if unavailable {
            return;
        }
        let _ = send(&ChatHistoryMoreRequest);
    });
    Transcript {
        root,
        session,
        at_bottom,
        initial_follow,
        last_top,
        scroll_container,
        generation,
        ready,
        initial_scroll,
        observe_scroll,
        scrolled,
        follow,
        reveal,
        note_scroll_input,
        scroll_input,
        jump_to_bottom,
        request_history,
    }
}
