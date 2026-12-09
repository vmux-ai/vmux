use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_ecs::{PageMetadata, PageOpenId};

#[derive(Component, Clone, Debug, Default)]
pub struct Current {
    pub(super) surface: Option<Entity>,
    pub(super) metadata: PageMetadata,
}

impl Current {
    pub fn new(surface: Option<Entity>, metadata: PageMetadata) -> Self {
        Self { surface, metadata }
    }

    pub fn surface(&self) -> Option<Entity> {
        self.surface
    }

    pub fn metadata(&self) -> &PageMetadata {
        &self.metadata
    }
}

#[derive(Component, Clone, Debug)]
pub struct Transition {
    request: PageOpenId,
    incoming: Entity,
    pub(super) deadline: Option<Instant>,
    pub(super) phase: Phase,
    readiness: Readiness,
    pub(super) previous: Vec<Entity>,
}

impl Transition {
    pub(super) fn new(request: PageOpenId, incoming: Entity, timeout: Duration) -> Self {
        let now = Instant::now();
        Self {
            request,
            incoming,
            deadline: now.checked_add(timeout),
            phase: Phase::Loading,
            readiness: Readiness::default(),
            previous: Vec::new(),
        }
    }

    pub fn request(&self) -> PageOpenId {
        self.request
    }

    pub fn incoming(&self) -> Entity {
        self.incoming
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub(super) fn surface_presented(hosted: bool, native_presented: bool, presented: bool) -> bool {
        native_presented || (!hosted && presented)
    }

    pub fn matches(&self, surface: Entity, request: PageOpenId) -> bool {
        self.incoming == surface && self.request == request
    }

    #[cfg(test)]
    pub(super) fn timed_out(&self) -> bool {
        self.timed_out_at(Instant::now())
    }

    pub(super) fn timed_out_at(&self, now: Instant) -> bool {
        !self.phase.is_terminal() && self.deadline.is_some_and(|deadline| now >= deadline)
    }

    pub(super) fn acknowledge(&mut self, kind: AckKind) {
        if self.phase.is_terminal() {
            return;
        }
        match kind {
            AckKind::Loaded => self.readiness.loaded = true,
            AckKind::Painted => self.readiness.painted = true,
            AckKind::Presented => self.readiness.presented = true,
            AckKind::Failed => {
                self.fail();
                return;
            }
        }
        if self.readiness.loaded {
            self.phase.advance_to(Phase::Loaded);
        }
        if self.readiness.loaded && self.readiness.painted {
            self.phase.advance_to(Phase::Painted);
        }
        if self.readiness.loaded && self.readiness.painted && self.readiness.presented {
            self.phase.advance_to(Phase::Presented);
        }
        if self.phase != Phase::Presented {
            return;
        }
        self.phase = Phase::Committed;
        self.deadline = None;
    }

    pub(super) fn wait_for_explicit_failure(&mut self) {
        self.deadline = None;
    }

    pub(super) fn fail(&mut self) {
        if self.phase.is_terminal() {
            return;
        }
        self.phase = Phase::Failed;
        self.deadline = None;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Readiness {
    loaded: bool,
    painted: bool,
    presented: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Loading,
    Loaded,
    Painted,
    Presented,
    Committed,
    Failed,
}

impl Phase {
    fn advance_to(&mut self, next: Self) {
        if *self < next && *self != Self::Failed {
            *self = next;
        }
    }

    pub(super) fn is_terminal(self) -> bool {
        matches!(self, Self::Committed | Self::Failed)
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct SurfaceOpacity(pub(super) f32);

impl SurfaceOpacity {
    pub fn value(self) -> f32 {
        self.0
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct Ack {
    pub(super) surface: Entity,
    pub(super) request: PageOpenId,
    pub(super) kind: AckKind,
}

impl Ack {
    pub(super) fn new(surface: Entity, request: PageOpenId, kind: AckKind) -> Self {
        Self {
            surface,
            request,
            kind,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum AckKind {
    Loaded,
    Painted,
    Presented,
    Failed,
}
