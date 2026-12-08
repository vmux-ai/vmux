use bevy_ecs::prelude::Component;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    Materialize,
    Resolve,
    #[default]
    Ready,
    Failed,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    phase: Phase,
    loaded: Option<u64>,
    pub(crate) dirty: Option<u64>,
    pub(crate) saving: Option<u64>,
    error: Option<String>,
}

pub struct StateOps<'a>(pub &'a State);

impl StateOps<'_> {
    pub fn phase(&self) -> Phase {
        self.0.phase
    }

    pub fn loaded(&self) -> Option<u64> {
        self.0.loaded
    }

    pub fn dirty(&self) -> Option<u64> {
        self.0.dirty
    }

    pub fn saving(&self) -> Option<u64> {
        self.0.saving
    }

    pub fn error(&self) -> Option<&str> {
        self.0.error.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.0.dirty.is_some()
    }
}

pub struct StateMut<'a>(pub &'a mut State);

impl StateMut<'_> {
    pub fn advance(&mut self) {
        let revision = self
            .0
            .loaded
            .unwrap_or_default()
            .max(self.0.dirty.unwrap_or_default())
            .max(self.0.saving.unwrap_or_default());
        self.0.dirty = Some(revision.saturating_add(1));
    }

    pub fn begin(&mut self) -> Option<u64> {
        if self.0.phase != Phase::Ready || self.0.saving.is_some() {
            return None;
        }
        let revision = self.0.dirty.take()?;
        self.0.saving = Some(revision);
        Some(revision)
    }

    pub fn succeed(&mut self, revision: u64) -> bool {
        if self.0.saving != Some(revision) {
            return false;
        }
        self.0.loaded = Some(revision);
        self.0.saving = None;
        self.0.error = None;
        true
    }

    pub fn retry(&mut self, revision: u64, error: String) -> bool {
        if self.0.saving != Some(revision) {
            return false;
        }
        self.0.saving = None;
        self.0.dirty = Some(self.0.dirty.unwrap_or_default().max(revision));
        self.0.error = Some(error);
        true
    }

    pub fn materialize(&mut self) {
        self.0.phase = Phase::Materialize;
    }

    pub fn resolve(&mut self) {
        self.0.phase = Phase::Resolve;
    }

    pub fn ready(&mut self) {
        self.0.phase = Phase::Ready;
    }

    pub fn fail(&mut self, error: String) {
        self.0.phase = Phase::Failed;
        self.0.error = Some(error);
    }
}
