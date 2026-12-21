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
    pub request: PageOpenId,
    pub incoming: Entity,
    pub(super) deadline: Option<Instant>,
    pub phase: Phase,
    pub(super) readiness: Readiness,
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

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Readiness {
    loaded: bool,
    painted: bool,
    presented: bool,
}

impl Readiness {
    pub(super) fn advance(
        &mut self,
        phase: &mut Phase,
        deadline: &mut Option<Instant>,
        kind: AckKind,
    ) {
        if phase.is_terminal() {
            return;
        }
        match kind {
            AckKind::Loaded => self.loaded = true,
            AckKind::Painted => self.painted = true,
            AckKind::Presented => self.presented = true,
            AckKind::Failed => {
                *phase = Phase::Failed;
                *deadline = None;
                return;
            }
        }
        if self.loaded {
            phase.advance_to(Phase::Loaded);
        }
        if self.loaded && self.painted {
            phase.advance_to(Phase::Painted);
        }
        if self.loaded && self.painted && self.presented {
            phase.advance_to(Phase::Presented);
        }
        if *phase != Phase::Presented {
            return;
        }
        *phase = Phase::Committed;
        *deadline = None;
    }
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
