use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{ArchivedAt, EntityTarget, LastActivatedAt};

use super::{ProviderKind, ProviderSessionId, Session, StageChangedAt};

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

#[derive(SystemParam)]
pub(super) struct CanonicalizationChanges<'w, 's> {
    sessions: Query<
        'w,
        's,
        (),
        (
            With<Session>,
            Or<(
                Added<Session>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
                Changed<LastActivatedAt>,
                Changed<StageChangedAt>,
                Changed<ArchivedAt>,
                Changed<crate::RunState>,
            )>,
        ),
    >,
    targets: Query<'w, 's, (), Or<(Added<EntityTarget<Session>>, Changed<EntityTarget<Session>>)>>,
    removed_sessions: RemovedComponents<'w, 's, Session>,
    removed_provider_kinds: RemovedComponents<'w, 's, ProviderKind>,
    removed_provider_ids: RemovedComponents<'w, 's, ProviderSessionId>,
    removed_activated_at: RemovedComponents<'w, 's, LastActivatedAt>,
    removed_stage_changed_at: RemovedComponents<'w, 's, StageChangedAt>,
    removed_archived_at: RemovedComponents<'w, 's, ArchivedAt>,
    removed_run_state: RemovedComponents<'w, 's, crate::RunState>,
    removed_targets: RemovedComponents<'w, 's, EntityTarget<Session>>,
}

impl CanonicalizationChanges<'_, '_> {
    pub(super) fn any(&mut self) -> bool {
        let mut removed = false;
        removed |= self.removed_sessions.read().count() > 0;
        removed |= self.removed_provider_kinds.read().count() > 0;
        removed |= self.removed_provider_ids.read().count() > 0;
        removed |= self.removed_activated_at.read().count() > 0;
        removed |= self.removed_stage_changed_at.read().count() > 0;
        removed |= self.removed_archived_at.read().count() > 0;
        removed |= self.removed_run_state.read().count() > 0;
        removed |= self.removed_targets.read().count() > 0;
        !self.sessions.is_empty() || !self.targets.is_empty() || removed
    }
}
