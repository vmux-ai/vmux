use dioxus::prelude::*;
use vmux_ui::hooks::send;

use super::super::scroll;
use super::transcript::Transcript;
use crate::event::ChatViewportChanged;

impl Transcript {
    pub(in super::super) fn observe_scroll(self, top: i32, distance: i32, height: i32) {
        if height <= 0
            || self.initial_scroll().is_empty()
            || self.root.peek().transcript.items.is_empty()
        {
            return;
        }
        let mut last_top = self.last_top;
        let previous = *last_top.peek();
        last_top.set(top);
        if (scroll::Observation {
            top,
            previous,
            distance,
            initial: *self.initial_follow.peek(),
        })
        .pauses_following()
        {
            self.stop_following();
        }
        if *self.initial_follow.peek() {
            return;
        }
        if distance <= 0 && !*self.at_bottom.peek() {
            let mut at_bottom = self.at_bottom;
            at_bottom.set(true);
        }
        if self.ready() && !self.session.peek().is_empty() {
            let loaded_start = self.root.peek().transcript.loaded_start;
            let _ = send(&ChatViewportChanged {
                session: self.session.peek().clone(),
                viewport: crate::event::ChatViewport {
                    top: top.max(0),
                    loaded_start,
                    following: distance <= 0,
                },
            });
        }
    }

    pub(in super::super) fn scrolled(self, event: &dioxus::html::ScrollData) {
        if event.client_height() <= 0 {
            return;
        }
        let top = event.scroll_top() as i32;
        let distance = event.scroll_height() - top - event.client_height();
        self.observe_scroll(top, distance, event.client_height());
        if vmux_ui::scroll::ScrollPreload::HISTORY.reached_start(event) {
            self.request_history();
        }
    }

    pub(in super::super) fn follow(self) {
        if !self.ready() || self.scroll_container.peek().is_none() {
            return;
        }
        let generation = self.root.read().transcript.generation;
        if generation != *self.generation.peek() {
            let first = *self.generation.peek() == 0;
            let mut current = self.generation;
            current.set(generation);
            if first
                && let Some(position) = self.root.peek().viewport.position
                && !position.following
            {
                let mut initial_follow = self.initial_follow;
                initial_follow.set(false);
                let mut at_bottom = self.at_bottom;
                at_bottom.set(false);
                return;
            }
            if !first
                && !self.session.peek().is_empty()
                && !*self.at_bottom.peek()
                && !*self.initial_follow.peek()
            {
                return;
            }
            let mut initial_follow = self.initial_follow;
            initial_follow.set(true);
            let mut at_bottom = self.at_bottom;
            at_bottom.set(true);
            let mut last_top = self.last_top;
            last_top.set(0);
        }
    }
}
