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
