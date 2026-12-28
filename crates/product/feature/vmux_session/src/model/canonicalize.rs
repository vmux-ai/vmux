use bevy_ecs::prelude::*;

#[derive(Clone, Copy)]
pub(super) struct ProviderSessionCandidate {
    pub(super) entity: Entity,
    pub(super) duplicate: Option<Entity>,
    pub(super) archived: bool,
    pub(super) active: bool,
    pub(super) targeted: bool,
    pub(super) activated_at: i64,
    pub(super) stage_changed_at: i64,
}

impl ProviderSessionCandidate {
    pub(super) fn priority(&self) -> (bool, bool, bool, i64, i64, u32) {
        (
            !self.archived,
            self.active,
            self.targeted,
            self.activated_at,
            self.stage_changed_at,
            self.entity.index().index(),
        )
    }
}
