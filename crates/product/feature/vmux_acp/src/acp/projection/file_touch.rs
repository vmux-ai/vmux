use agent_client_protocol::schema::v1::{ToolCallLocation, ToolCallStatus, ToolKind};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::FileTouchKind;
use vmux_ecs::Order;

use super::AcpToolCallId;

#[derive(Component)]
pub(super) struct AcpFileTouch {
    kind: ToolKind,
    locations: Vec<ToolCallLocation>,
    has_pending_edit: bool,
}

impl AcpFileTouch {
    pub(super) const ACTIVE_LIMIT: usize = 1024;
    pub(super) const FINALIZED_LIMIT: usize = 1024;
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct AcpFinalizedFileTouch;

#[derive(SystemParam)]
pub(super) struct ActiveFileTouches<'w, 's> {
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Order,
            &'static AcpToolCallId,
            &'static mut AcpFileTouch,
        ),
    >,
}

impl ActiveFileTouches<'_, '_> {
    fn file_touch_kind(kind: ToolKind) -> Option<FileTouchKind> {
        match kind {
            ToolKind::Read => Some(FileTouchKind::Read),
            ToolKind::Edit | ToolKind::Delete | ToolKind::Move => Some(FileTouchKind::Edit),
            _ => None,
        }
    }

    fn touches(state: &AcpFileTouch) -> Vec<(String, Option<u32>, FileTouchKind)> {
        let Some(kind) = Self::file_touch_kind(state.kind) else {
            return Vec::new();
        };
        let mut items = Vec::with_capacity(state.locations.len());
        for location in &state.locations {
            items.push((
                location.path.to_string_lossy().into_owned(),
                location.line,
                kind,
            ));
        }
        items
    }

    fn update(
        state: &mut AcpFileTouch,
        kind: Option<ToolKind>,
        locations: Option<&[ToolCallLocation]>,
        status: Option<ToolCallStatus>,
        full_update: bool,
    ) -> (Vec<(String, Option<u32>, FileTouchKind)>, bool) {
        let identity_changed = full_update
            || kind.is_some_and(|kind| kind != state.kind)
            || locations.is_some_and(|locations| locations != state.locations);
        if let Some(kind) = kind {
            state.kind = kind;
        }
        if let Some(locations) = locations {
            state.locations = locations.to_vec();
        }
        match status {
            Some(ToolCallStatus::Failed) => {
                state.has_pending_edit = false;
                (Vec::new(), true)
            }
            Some(ToolCallStatus::Completed) => {
                let emitted = if identity_changed {
                    Self::touches(state)
                } else if state.has_pending_edit {
                    state.has_pending_edit = false;
                    Self::touches(state)
                } else {
                    Vec::new()
                };
                (emitted, true)
            }
            _ if identity_changed => {
                state.has_pending_edit = matches!(
                    state.kind,
                    ToolKind::Edit | ToolKind::Delete | ToolKind::Move
                );
                (Self::touches(state), false)
            }
            _ => (Vec::new(), false),
        }
    }

    fn oldest_to_evict(&self, session: Entity) -> Option<Entity> {
        let mut count = 0usize;
        let mut oldest: Option<(u32, Entity)> = None;
        for (entity, parent, order, _, _) in &self.entries {
            if parent.parent() != session {
                continue;
            }
            count += 1;
            if oldest.is_none_or(|(best, _)| order.0 < best) {
                oldest = Some((order.0, entity));
            }
        }
        (count >= AcpFileTouch::ACTIVE_LIMIT)
            .then(|| oldest.map(|(_, entity)| entity))
            .flatten()
    }
}

#[derive(SystemParam)]
pub(super) struct FinalizedFileTouches<'w, 's> {
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Order,
            &'static AcpToolCallId,
        ),
        With<AcpFinalizedFileTouch>,
    >,
}

impl FinalizedFileTouches<'_, '_> {
    fn contains(&self, session: Entity, call_id: &str) -> bool {
        self.entries
            .iter()
            .any(|(_, parent, _, id)| parent.parent() == session && id.0 == call_id)
    }

    fn oldest_to_evict(&self, session: Entity) -> Option<Entity> {
        let mut count = 0usize;
        let mut oldest: Option<(u32, Entity)> = None;
        for (entity, parent, order, _) in &self.entries {
            if parent.parent() == session {
                count += 1;
                if oldest.is_none_or(|(best, _)| order.0 < best) {
                    oldest = Some((order.0, entity));
                }
            }
        }
        (count >= AcpFileTouch::FINALIZED_LIMIT)
            .then(|| oldest.map(|(_, entity)| entity))
            .flatten()
    }
}

#[derive(SystemParam)]
pub(super) struct FileTouchTracker<'w, 's> {
    active: ActiveFileTouches<'w, 's>,
    finalized: FinalizedFileTouches<'w, 's>,
    commands: Commands<'w, 's>,
}

impl FileTouchTracker<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn project(
        &mut self,
        session: Entity,
        call_id: &str,
        kind: Option<ToolKind>,
        locations: Option<&[ToolCallLocation]>,
        status: Option<ToolCallStatus>,
        full_update: bool,
        order: Order,
    ) -> Vec<(String, Option<u32>, FileTouchKind)> {
        if self.finalized.contains(session, call_id) {
            return Vec::new();
        }
        let existing = self
            .active
            .entries
            .iter()
            .find_map(|(entity, parent, _, id, _)| {
                (parent.parent() == session && id.0 == call_id).then_some(entity)
            });
        let should_track = existing.is_some()
            || kind.is_some_and(|kind| ActiveFileTouches::file_touch_kind(kind).is_some())
            || locations.is_some_and(|locations| !locations.is_empty());
        if !should_track {
            return Vec::new();
        }
        let (emitted, finalized) = if let Some(entity) = existing {
            let Ok((_, _, _, _, mut state)) = self.active.entries.get_mut(entity) else {
                return Vec::new();
            };
            let result =
                ActiveFileTouches::update(&mut state, kind, locations, status, full_update);
            if result.1 {
                self.commands.entity(entity).despawn();
            }
            result
        } else {
            let mut state = AcpFileTouch {
                kind: ToolKind::default(),
                locations: Vec::new(),
                has_pending_edit: false,
            };
            let result =
                ActiveFileTouches::update(&mut state, kind, locations, status, full_update);
            if !result.1 {
                if let Some(evict) = self.active.oldest_to_evict(session) {
                    self.commands.entity(evict).despawn();
                }
                self.commands.spawn((
                    state,
                    AcpToolCallId(call_id.to_string()),
                    order,
                    ChildOf(session),
                ));
            }
            result
        };
        if finalized {
            if let Some(evict) = self.finalized.oldest_to_evict(session) {
                self.commands.entity(evict).despawn();
            }
            self.commands.spawn((
                AcpFinalizedFileTouch,
                AcpToolCallId(call_id.to_string()),
                order,
                ChildOf(session),
            ));
        }
        emitted
    }

    pub(super) fn clear(&mut self, session: Entity) {
        let active = self
            .active
            .entries
            .iter()
            .filter(|(_, p, _, _, _)| p.parent() == session)
            .map(|(e, ..)| e);
        let finalized = self
            .finalized
            .entries
            .iter()
            .filter(|(_, p, _, _)| p.parent() == session)
            .map(|(e, ..)| e);
        for entity in active.chain(finalized) {
            self.commands.entity(entity).despawn();
        }
    }
}
