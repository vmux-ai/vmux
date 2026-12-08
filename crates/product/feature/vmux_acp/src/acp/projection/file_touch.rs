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

struct AcpFileTouchMut<'a>(&'a mut AcpFileTouch);

impl AcpFileTouchMut<'_> {
    fn file_touch_kind(kind: ToolKind) -> Option<FileTouchKind> {
        match kind {
            ToolKind::Read => Some(FileTouchKind::Read),
            ToolKind::Edit | ToolKind::Delete | ToolKind::Move => Some(FileTouchKind::Edit),
            _ => None,
        }
    }

    fn is_edit(kind: ToolKind) -> bool {
        matches!(kind, ToolKind::Edit | ToolKind::Delete | ToolKind::Move)
    }

    fn touches(&self) -> Vec<(String, Option<u32>, FileTouchKind)> {
        let Some(kind) = Self::file_touch_kind(self.0.kind) else {
            return Vec::new();
        };
        let mut items = Vec::with_capacity(self.0.locations.len());
        for location in &self.0.locations {
            items.push((
                location.path.to_string_lossy().into_owned(),
                location.line,
                kind,
            ));
        }
        items
    }

    fn update(
        &mut self,
        kind: Option<ToolKind>,
        locations: Option<&[ToolCallLocation]>,
        status: Option<ToolCallStatus>,
        full_update: bool,
    ) -> (Vec<(String, Option<u32>, FileTouchKind)>, bool) {
        let identity_changed = full_update
            || kind.is_some_and(|kind| kind != self.0.kind)
            || locations.is_some_and(|locations| locations != self.0.locations);
        if let Some(kind) = kind {
            self.0.kind = kind;
        }
        if let Some(locations) = locations {
            self.0.locations = locations.to_vec();
        }
        match status {
            Some(ToolCallStatus::Failed) => {
                self.0.has_pending_edit = false;
                (Vec::new(), true)
            }
            Some(ToolCallStatus::Completed) => {
                let emitted = if identity_changed {
                    self.touches()
                } else if self.0.has_pending_edit {
                    self.0.has_pending_edit = false;
                    self.touches()
                } else {
                    Vec::new()
                };
                (emitted, true)
            }
            _ if identity_changed => {
                self.0.has_pending_edit = Self::is_edit(self.0.kind);
                (self.touches(), false)
            }
            _ => (Vec::new(), false),
        }
    }
}

#[derive(Component)]
pub(super) struct AcpFinalizedFileTouch;

#[derive(SystemParam)]
pub(super) struct FileTouchTracker<'w, 's> {
    pub(super) active: Query<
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
    pub(super) finalized: Query<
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
    pub(super) commands: Commands<'w, 's>,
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
            || kind.is_some_and(|kind| AcpFileTouchMut::file_touch_kind(kind).is_some())
            || locations.is_some_and(|locations| !locations.is_empty());
        if !should_track {
            return Vec::new();
        }
        let (emitted, finalized) = if let Some(entity) = existing {
            let Ok((_, _, _, _, mut state)) = self.active.get_mut(entity) else {
                return Vec::new();
            };
            let result = AcpFileTouchMut(&mut state).update(kind, locations, status, full_update);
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
            let result = AcpFileTouchMut(&mut state).update(kind, locations, status, full_update);
            if !result.1 {
                self.evict_oldest_active(session);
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
            self.evict_oldest_finalized(session);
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
        for (entity, parent, _, _, _) in &self.active {
            if parent.parent() == session {
                self.commands.entity(entity).despawn();
            }
        }
        for (entity, parent, _, _) in &self.finalized {
            if parent.parent() == session {
                self.commands.entity(entity).despawn();
            }
        }
    }
}
