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

impl State {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn loaded(&self) -> Option<u64> {
        self.loaded
    }

    pub fn dirty(&self) -> Option<u64> {
        self.dirty
    }

    pub fn saving(&self) -> Option<u64> {
        self.saving
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.is_some()
    }

    pub fn advance(&mut self) {
        let revision = self
            .loaded
            .unwrap_or_default()
            .max(self.dirty.unwrap_or_default())
            .max(self.saving.unwrap_or_default());
        self.dirty = Some(revision.saturating_add(1));
    }

    pub fn begin(&mut self) -> Option<u64> {
        if self.phase != Phase::Ready || self.saving.is_some() {
            return None;
        }
        let revision = self.dirty.take()?;
        self.saving = Some(revision);
        Some(revision)
    }

    pub fn succeed(&mut self, revision: u64) -> bool {
        if self.saving != Some(revision) {
            return false;
        }
        self.loaded = Some(revision);
        self.saving = None;
        self.error = None;
        true
    }

    pub fn retry(&mut self, revision: u64, error: String) -> bool {
        if self.saving != Some(revision) {
            return false;
        }
        self.saving = None;
        self.dirty = Some(self.dirty.unwrap_or_default().max(revision));
        self.error = Some(error);
        true
    }

    pub fn materialize(&mut self) {
        self.phase = Phase::Materialize;
    }

    pub fn resolve(&mut self) {
        self.phase = Phase::Resolve;
    }

    pub fn ready(&mut self) {
        self.phase = Phase::Ready;
    }

    pub fn fail(&mut self, error: String) {
        self.phase = Phase::Failed;
        self.error = Some(error);
    }
}
