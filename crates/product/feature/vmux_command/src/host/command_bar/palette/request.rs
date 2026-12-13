use std::time::{Duration, Instant};

use bevy_ecs::prelude::{Component, Entity};
use vmux_api::command_bar::OpenId;

#[derive(Clone, Copy, Default)]
pub(super) struct OpenVersion {
    initialized: bool,
    open_id: OpenId,
    last_opened: u64,
    generation: RequestGeneration,
}

impl OpenVersion {
    pub(super) fn accept(&mut self, open_id: OpenId) -> Option<bool> {
        if self.initialized && self.open_id == open_id {
            return Some(false);
        }
        if !open_id.is_open() {
            self.initialized = true;
            self.open_id = open_id;
            self.generation.advance();
            return Some(true);
        }
        if self.initialized && open_id.0 < self.last_opened {
            return None;
        }
        self.initialized = true;
        self.open_id = open_id;
        self.last_opened = open_id.0;
        self.generation.advance();
        Some(true)
    }

    pub(super) fn matches(&self, open_id: OpenId) -> bool {
        self.initialized && self.open_id == open_id
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.current()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RequestGeneration(u64);

impl RequestGeneration {
    pub(super) fn advance(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1).max(1);
        self.0
    }

    pub(super) fn current(&self) -> u64 {
        self.0
    }

    pub(super) fn matches(&self, generation: u64) -> bool {
        generation != 0 && self.0 == generation
    }
}

pub(super) struct RequestDelay {
    pub(super) target: Entity,
    pub(super) generation: u64,
    pub(super) query: String,
    due: Instant,
}

impl RequestDelay {
    pub(super) fn new(
        target: Entity,
        generation: u64,
        query: String,
        clock: Option<&vmux_ecs::time::Clock>,
        delay: Duration,
    ) -> Self {
        let now = clock.map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        Self {
            target,
            generation,
            query,
            due: now + delay,
        }
    }

    pub(super) fn remaining(&self, clock: Option<&vmux_ecs::time::Clock>) -> Option<Duration> {
        let now = clock.map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        (now < self.due).then(|| self.due.saturating_duration_since(now))
    }
}

#[derive(Component)]
pub(super) struct MediaRequestDelay(pub(super) RequestDelay);

#[derive(Component)]
pub(super) struct MediaResponsePending {
    pub(super) target: Entity,
    pub(super) generation: u64,
    pub(super) query: String,
}
