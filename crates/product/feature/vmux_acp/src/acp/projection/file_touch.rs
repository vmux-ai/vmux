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
        let seen =
            |parent: &ChildOf, id: &AcpToolCallId| parent.parent() == session && id.0 == call_id;
        if self.finalized.iter().any(|t| seen(t.1, t.3)) {
            return Vec::new();
        }
        let existing = self.active.iter().find(|t| seen(t.1, t.3)).map(|t| t.0);
        let has_touch = kind.is_some_and(|k| ToolTouchKind(k).file_touch_kind().is_some());
        if existing.is_none() && !has_touch && locations.is_none_or(<[ToolCallLocation]>::is_empty)
        {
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
                if let Some(e) = Self::oldest_entry(session, AcpFileTouch::ACTIVE_LIMIT, iter) {
                    self.commands.entity(e).despawn();
                }
                let id = AcpToolCallId(call_id.into());
                self.commands.spawn((state, id, order, ChildOf(session)));
            }
            result
        };
        if finalized {
            let iter = self.finalized.iter().map(|t| (t.0, t.1.parent(), t.2.0));
            if let Some(e) = Self::oldest_entry(session, AcpFileTouch::FINALIZED_LIMIT, iter) {
                self.commands.entity(e).despawn();
            }
            let id = AcpToolCallId(call_id.into());
            self.commands
                .spawn((AcpFinalizedFileTouch, id, order, ChildOf(session)));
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

    fn oldest_entry(
        session: Entity,
        limit: usize,
        entries: impl Iterator<Item = (Entity, Entity, u32)>,
    ) -> Option<Entity> {
        let (mut count, mut oldest) = (0usize, None::<(u32, Entity)>);
        for (entity, parent, order) in entries {
            if parent != session {
                continue;
            }
            count += 1;
            if oldest.is_none_or(|(best, _)| order < best) {
                oldest = Some((order, entity));
            }
        }
        (count >= limit).then_some(oldest)?.map(|(_, e)| e)
    }
}
