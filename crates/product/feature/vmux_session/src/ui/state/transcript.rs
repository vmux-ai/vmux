use dioxus::prelude::*;
use vmux_ui::hooks::send;

use super::super::scroll;
use crate::event::{ChatHistoryMoreRequest, ChatTranscriptState};
use crate::state::ChatUiState;

#[derive(Clone, Copy, PartialEq)]
pub struct Transcript {
    pub(super) root: Signal<ChatUiState>,
    pub(super) session: Signal<String>,
    pub at_bottom: Signal<bool>,
    pub initial_follow: Signal<bool>,
    pub(super) last_top: Signal<i32>,
    pub scroll_container: scroll::Container,
    pub(super) generation: Signal<u64>,
}

pub fn use_transcript(root: Signal<ChatUiState>, session: String) -> Transcript {
    Transcript {
        root,
        session: use_signal(move || session),
        at_bottom: use_signal(|| true),
        initial_follow: use_signal(|| true),
        last_top: use_signal(|| 0),
        scroll_container: use_signal(|| None),
        generation: use_signal(|| 0),
    }
}

impl Transcript {
    pub(in super::super) fn session_id(self) -> String {
        (self.session)()
    }

    pub fn current(self) -> ChatTranscriptState {
        self.root.read().transcript.clone()
    }

    pub fn activity_counts(self) -> (u32, u32) {
        let root = self.root.read();
        (
            root.transcript.active_subagents,
            root.transcript.active_tasks,
        )
    }

    pub fn ready(self) -> bool {
        let root = self.root.read();
        root.transcript_revision > 0
            && (self.session.peek().is_empty() || root.viewport.session == *self.session.peek())
    }

    pub fn revision(self) -> u64 {
        self.root.read().transcript_revision
    }

    pub(in super::super) fn initial_scroll(self) -> String {
        let root = self.root.read();
        if !self.ready() || root.snapshot.transcript_loading && root.snapshot.status != "errored" {
            return String::new();
        }
        if let Some(position) = root.viewport.position
            && !position.following
        {
            return position.top.max(0).to_string();
        }
        "bottom".to_string()
    }

    pub(in super::super) fn note_scroll_input(self) {
        if *self.initial_follow.peek() {
            let mut initial_follow = self.initial_follow;
            initial_follow.set(false);
        }
    }

    pub(in super::super) fn scroll_input(self) {
        self.note_scroll_input();
        if *self.last_top.peek() <= 0
            && (self.root.peek().transcript.loaded_start > 0
                || self.root.peek().transcript.has_older)
        {
            self.stop_following();
            self.request_history();
        }
    }

    pub(super) fn stop_following(self) {
        self.note_scroll_input();
        if *self.at_bottom.peek() {
            let mut at_bottom = self.at_bottom;
            at_bottom.set(false);
        }
    }

    pub(in super::super) fn reveal(self, target: &str) {
        self.stop_following();
        vmux_ui::scroll::ScrollIntoView::section(
            "chat-scroll",
            target,
            dioxus::html::ScrollBehavior::Smooth,
        );
    }

    pub(in super::super) fn request_history(self) {
        if *self.initial_follow.peek() {
            return;
        }
        let unavailable = {
            let root = self.root.peek();
            root.transcript.loading
                || root.transcript.loaded_start == 0 && !root.transcript.has_older
        };
        if unavailable {
            return;
        }
        let _ = send(&ChatHistoryMoreRequest);
    }
}
