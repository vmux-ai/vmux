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
}

#[derive(Clone, Copy)]
pub struct CurrentOps<'a>(pub &'a Current);

impl<'a> CurrentOps<'a> {
    pub fn surface(self) -> Option<Entity> {
        self.0.surface
    }

    pub fn metadata(self) -> &'a PageMetadata {
        &self.0.metadata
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
}

pub struct TransitionOps<'a>(pub &'a Transition);

impl TransitionOps<'_> {
    pub fn request(self) -> PageOpenId {
        self.0.request
    }

    pub fn incoming(self) -> Entity {
        self.0.incoming
    }

    pub fn phase(self) -> Phase {
        self.0.phase
    }

    pub(super) fn surface_presented(hosted: bool, native_presented: bool, presented: bool) -> bool {
        native_presented || (!hosted && presented)
    }

    pub fn matches(self, surface: Entity, request: PageOpenId) -> bool {
        self.0.incoming == surface && self.0.request == request
    }

    #[cfg(test)]
    pub(super) fn timed_out(self) -> bool {
        self.timed_out_at(Instant::now())
    }

    pub(super) fn timed_out_at(self, now: Instant) -> bool {
        !self.0.phase.is_terminal() && self.0.deadline.is_some_and(|deadline| now >= deadline)
    }
}

pub(super) struct TransitionMut<'a>(pub(super) &'a mut Transition);

impl TransitionMut<'_> {
    pub(super) fn acknowledge(self, kind: AckKind) {
        if self.0.phase.is_terminal() {
            return;
        }
        match kind {
            AckKind::Loaded => self.0.readiness.loaded = true,
            AckKind::Painted => self.0.readiness.painted = true,
            AckKind::Presented => self.0.readiness.presented = true,
            AckKind::Failed => {
                TransitionMut(self.0).fail();
                return;
            }
        }
        if self.0.readiness.loaded {
            self.0.phase.advance_to(Phase::Loaded);
        }
        if self.0.readiness.loaded && self.0.readiness.painted {
            self.0.phase.advance_to(Phase::Painted);
        }
        if self.0.readiness.loaded && self.0.readiness.painted && self.0.readiness.presented {
            self.0.phase.advance_to(Phase::Presented);
        }
        if self.0.phase != Phase::Presented {
            return;
        }
        self.0.phase = Phase::Committed;
        self.0.deadline = None;
    }

    pub(super) fn wait_for_explicit_failure(self) {
        self.0.deadline = None;
    }

    pub(super) fn fail(self) {
        if self.0.phase.is_terminal() {
            return;
        }
        self.0.phase = Phase::Failed;
        self.0.deadline = None;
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
pub struct SurfaceOpacity(pub f32);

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
