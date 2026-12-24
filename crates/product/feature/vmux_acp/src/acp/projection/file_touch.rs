use agent_client_protocol::schema::v1::{ToolCallLocation, ToolCallStatus, ToolKind};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::FileTouchKind;
use vmux_ecs::Order;

use super::AcpToolCallId;

#[derive(Component, Default)]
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

struct ToolTouchKind(ToolKind);

impl ToolTouchKind {
    fn file_touch_kind(self) -> Option<FileTouchKind> {
        match self.0 {
            ToolKind::Read => Some(FileTouchKind::Read),
            ToolKind::Edit | ToolKind::Delete | ToolKind::Move => Some(FileTouchKind::Edit),
            _ => None,
        }
    }
}

struct ToolTouchChange<'a> {
    kind: Option<ToolKind>,
    locations: Option<&'a [ToolCallLocation]>,
    status: Option<ToolCallStatus>,
    full_update: bool,
}

impl ToolTouchChange<'_> {
    fn touches(state: &AcpFileTouch) -> Vec<(String, Option<u32>, FileTouchKind)> {
        let Some(kind) = ToolTouchKind(state.kind).file_touch_kind() else {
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

    fn apply(&self, state: &mut AcpFileTouch) -> (Vec<(String, Option<u32>, FileTouchKind)>, bool) {
        let identity_changed = self.full_update
            || self.kind.is_some_and(|kind| kind != state.kind)
            || self
                .locations
                .is_some_and(|locations| locations != state.locations);
        if let Some(kind) = self.kind {
            state.kind = kind;
        }
        if let Some(locations) = self.locations {
            state.locations = locations.to_vec();
        }
        match self.status {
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
}

struct TouchEviction {
    session: Entity,
    limit: usize,
}

impl TouchEviction {
    fn oldest(self, entries: impl Iterator<Item = (Entity, Entity, u32)>) -> Option<Entity> {
        let mut count = 0usize;
        let mut oldest: Option<(u32, Entity)> = None;
        for (entity, parent, order) in entries {
            if parent != self.session {
                continue;
            }
            count += 1;
            if oldest.is_none_or(|(best, _)| order < best) {
                oldest = Some((order, entity));
            }
        }
        (count >= self.limit)
            .then(|| oldest.map(|(_, entity)| entity))
            .flatten()
    }
}

#[derive(SystemParam)]
pub(super) struct FileTouchTracker<'w, 's> {
    active: Query<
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
    finalized: Query<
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
        if self
            .finalized
            .iter()
            .any(|(_, parent, _, id)| parent.parent() == session && id.0 == call_id)
        {
            return Vec::new();
        }
        let existing = self.active.iter().find_map(|(entity, parent, _, id, _)| {
            (parent.parent() == session && id.0 == call_id).then_some(entity)
        });
        let should_track = existing.is_some()
            || kind.is_some_and(|kind| ToolTouchKind(kind).file_touch_kind().is_some())
            || locations.is_some_and(|locations| !locations.is_empty());
        if !should_track {
            return Vec::new();
        }
        let change = ToolTouchChange {
            kind,
            locations,
            status,
            full_update,
        };
        let (emitted, finalized) = if let Some(entity) = existing {
            let Ok((_, _, _, _, mut state)) = self.active.get_mut(entity) else {
                return Vec::new();
            };
            let result = change.apply(&mut state);
            if result.1 {
                self.commands.entity(entity).despawn();
            }
            result
        } else {
            let mut state = AcpFileTouch::default();
            let result = change.apply(&mut state);
            if !result.1 {
                let iter = self.active.iter().map(|t| (t.0, t.1.parent(), t.2.0));
                if let Some(e) = (TouchEviction {
                    session,
                    limit: AcpFileTouch::ACTIVE_LIMIT,
                })
                .oldest(iter)
                {
                    self.commands.entity(e).despawn();
                }
                self.commands.spawn((
                    state,
                    AcpToolCallId(call_id.into()),
                    order,
                    ChildOf(session),
                ));
            }
            result
        };
        if finalized {
            let iter = self.finalized.iter().map(|t| (t.0, t.1.parent(), t.2.0));
            if let Some(e) = (TouchEviction {
                session,
                limit: AcpFileTouch::FINALIZED_LIMIT,
            })
            .oldest(iter)
            {
                self.commands.entity(e).despawn();
            }
            self.commands.spawn((
                AcpFinalizedFileTouch,
                AcpToolCallId(call_id.into()),
                order,
                ChildOf(session),
            ));
        }
        emitted
    }

    pub(super) fn clear(&mut self, session: Entity) {
        let active = self
            .active
            .iter()
            .filter(|t| t.1.parent() == session)
            .map(|t| t.0);
        let finalized = self
            .finalized
            .iter()
            .filter(|t| t.1.parent() == session)
            .map(|t| t.0);
        for entity in active.chain(finalized) {
            self.commands.entity(entity).despawn();
        }
    }
}
