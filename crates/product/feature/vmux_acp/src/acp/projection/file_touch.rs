use agent_client_protocol::schema::v1::{
    SessionUpdate, ToolCallLocation, ToolCallStatus, ToolKind,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::FileTouchKind;
use vmux_ecs::Order;

use super::{
    AcpProjectionOrder, AcpToolCallId, ApplySessionUpdate, BeginHistoryReplay, EmitFileTouched,
    FinishHistoryReplay, ParsedToolContent,
};
use crate::acp::AcpHistoryReplay;

pub(super) struct FileTouchPlugin;

impl Plugin for FileTouchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(clear_on_begin)
            .add_observer(clear_on_finish)
            .add_observer(extract)
            .add_observer(record);
    }
}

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

#[derive(EntityEvent)]
struct ProjectTouch {
    #[event_target]
    session: Entity,
    call_id: String,
    kind: Option<ToolKind>,
    locations: Option<Vec<ToolCallLocation>>,
    status: Option<ToolCallStatus>,
    full_update: bool,
    replay_active: bool,
}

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

fn clear_on_begin(
    trigger: On<BeginHistoryReplay>,
    active: Query<(Entity, &ChildOf), With<AcpFileTouch>>,
    finalized: Query<(Entity, &ChildOf), With<AcpFinalizedFileTouch>>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    for (entity, parent) in &active {
        if parent.parent() == session {
            commands.entity(entity).despawn();
        }
    }
    for (entity, parent) in &finalized {
        if parent.parent() == session {
            commands.entity(entity).despawn();
        }
    }
}

fn clear_on_finish(
    trigger: On<FinishHistoryReplay>,
    active: Query<(Entity, &ChildOf), With<AcpFileTouch>>,
    finalized: Query<(Entity, &ChildOf), With<AcpFinalizedFileTouch>>,
    mut commands: Commands,
) {
    if trigger.event().loaded {
        return;
    }
    let session = trigger.event().session;
    for (entity, parent) in &active {
        if parent.parent() == session {
            commands.entity(entity).despawn();
        }
    }
    for (entity, parent) in &finalized {
        if parent.parent() == session {
            commands.entity(entity).despawn();
        }
    }
}

fn extract(
    trigger: On<ApplySessionUpdate>,
    sessions: Query<&AcpHistoryReplay>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok(replay) = sessions.get(session) else {
        return;
    };
    let event = match trigger.event().update.as_ref() {
        SessionUpdate::ToolCall(tc) => {
            let locations = if tc.locations.is_empty() {
                ParsedToolContent::from(tc.content.as_slice()).diff_locations
            } else {
                tc.locations.clone()
            };
            ProjectTouch {
                session,
                call_id: tc.tool_call_id.to_string(),
                kind: Some(tc.kind),
                locations: Some(locations),
                status: Some(tc.status),
                full_update: true,
                replay_active: replay.active,
            }
        }
        SessionUpdate::ToolCallUpdate(update) => {
            let diff_locs = update
                .fields
                .content
                .as_deref()
                .map(|content| ParsedToolContent::from(content).diff_locations)
                .unwrap_or_default();
            let explicit = update.fields.locations.as_deref();
            let locations =
                if explicit.is_none_or(<[ToolCallLocation]>::is_empty) && !diff_locs.is_empty() {
                    Some(diff_locs)
                } else {
                    update.fields.locations.clone()
                };
            ProjectTouch {
                session,
                call_id: update.tool_call_id.to_string(),
                kind: update.fields.kind,
                locations,
                status: update.fields.status,
                full_update: false,
                replay_active: replay.active,
            }
        }
        _ => return,
    };
    commands.trigger(event);
}

fn record(
    trigger: On<ProjectTouch>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut active: Query<(Entity, &ChildOf, &Order, &AcpToolCallId, &mut AcpFileTouch)>,
    finalized: Query<(Entity, &ChildOf, &Order, &AcpToolCallId), With<AcpFinalizedFileTouch>>,
    mut commands: Commands,
) {
    let input = trigger.event();
    let session = input.session;
    let order = match orders.get_mut(session) {
        Ok(mut counter) => {
            let current = counter.0;
            counter.0 = counter.0.saturating_add(1);
            Order(current)
        }
        Err(_) => Order(0),
    };
    if finalized
        .iter()
        .any(|(_, p, _, id)| p.parent() == session && id.0 == input.call_id)
    {
        return;
    }
    let existing = active
        .iter()
        .find(|(_, p, _, id, _)| p.parent() == session && id.0 == input.call_id)
        .map(|(entity, ..)| entity);
    let has_touch = input
        .kind
        .is_some_and(|k| ToolTouchKind(k).file_touch_kind().is_some());
    if existing.is_none()
        && !has_touch
        && input
            .locations
            .as_deref()
            .is_none_or(<[ToolCallLocation]>::is_empty)
    {
        return;
    }
    let change = ToolTouchChange {
        kind: input.kind,
        locations: input.locations.as_deref(),
        status: input.status,
        full_update: input.full_update,
    };
    let (emitted, done) = if let Some(entity) = existing {
        let Ok((_, _, _, _, mut state)) = active.get_mut(entity) else {
            return;
        };
        let result = change.apply(&mut state);
        if result.1 {
            commands.entity(entity).despawn();
        }
        result
    } else {
        let mut state = AcpFileTouch::default();
        let result = change.apply(&mut state);
        if !result.1 {
            let active_for_session = active.iter().filter(|(_, p, ..)| p.parent() == session);
            if active_for_session.clone().count() >= AcpFileTouch::ACTIVE_LIMIT
                && let Some((oldest, ..)) = active_for_session.min_by_key(|(_, _, o, ..)| o.0)
            {
                commands.entity(oldest).despawn();
            }
            commands.spawn((
                state,
                AcpToolCallId(input.call_id.clone()),
                order,
                ChildOf(session),
            ));
        }
        result
    };
    if done {
        let fin_for_session = finalized.iter().filter(|(_, p, ..)| p.parent() == session);
        if fin_for_session.clone().count() >= AcpFileTouch::FINALIZED_LIMIT
            && let Some((oldest, ..)) = fin_for_session.min_by_key(|(_, _, o, ..)| o.0)
        {
            commands.entity(oldest).despawn();
        }
        commands.spawn((
            AcpFinalizedFileTouch,
            AcpToolCallId(input.call_id.clone()),
            order,
            ChildOf(session),
        ));
    }
    if !input.replay_active {
        for (path, line, kind) in emitted {
            commands.trigger(EmitFileTouched {
                session,
                path,
                line,
                kind,
            });
        }
    }
}
