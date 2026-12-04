use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::name::Name;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query};
use vmux_api::session::SessionId;
use vmux_ecs::{CreatedAt, Cwd, Order};
use vmux_session::host::{ChatRuntime, Conversation, LiveTurn, Log};

use super::{
    CloseTeam, LeaveScreen, LeaveSession, MobileRoute, OpenSession, OpenTeam, RestartSession,
    SelectedSession, SessionAdmitPhase, SessionGeneration, SessionInvalidateSet, StreamConnected,
    StreamRestartPending, SwitchTabIntent,
};
use crate::InvalidateSet;
use crate::catalog::{RemoteSessionDetails, RemoteSessionItem};
use crate::connection::{ActiveConnectionHandle, ConnectionSource, MobileRoot, SourceInvalidated};

pub(super) struct SessionNavigationPlugin;

impl BevyPlugin for SessionNavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (admit_switch_tab, admit_team, admit_leave_screen)
                .chain()
                .in_set(SessionAdmitPhase::Navigation),
        )
        .add_systems(
            PreUpdate,
            (leave, open, restart)
                .chain()
                .in_set(InvalidateSet)
                .in_set(SessionInvalidateSet),
        );
    }
}

fn admit_switch_tab(
    mut requests: MessageReader<SwitchTabIntent>,
    sources: Query<Entity, With<ConnectionSource>>,
    sessions: Query<(&ChildOf, &Order, &SessionId), With<RemoteSessionItem>>,
    mut openings: MessageWriter<OpenSession>,
) {
    let Ok(source) = sources.single() else {
        return;
    };
    for request in requests.read() {
        let Ok(target_order) = u32::try_from(request.index) else {
            continue;
        };
        for (parent, order, sid) in &sessions {
            if parent.parent() == source && order.0 == target_order {
                openings.write(OpenSession(sid.clone()));
                break;
            }
        }
    }
}

fn admit_team(
    mut open_team: MessageReader<OpenTeam>,
    mut close_team: MessageReader<CloseTeam>,
    mut roots: Query<(&mut MobileRoute, Option<&SelectedSession>), With<MobileRoot>>,
) {
    let Ok((mut route, selected)) = roots.single_mut() else {
        return;
    };
    if open_team.read().count() > 0 {
        *route = MobileRoute::Team;
    }
    if close_team.read().count() > 0 && *route == MobileRoute::Team {
        *route = if selected.is_some() {
            MobileRoute::Session
        } else {
            MobileRoute::Start
        };
    }
}

fn admit_leave_screen(
    mut requests: MessageReader<LeaveScreen>,
    mut roots: Query<&mut MobileRoute, With<MobileRoot>>,
    mut leaves: MessageWriter<LeaveSession>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok(mut route) = roots.single_mut() else {
        return;
    };
    *route = MobileRoute::Start;
    leaves.write(LeaveSession);
}

type SessionCatalogLookup<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static SessionId,
        &'static Name,
        &'static Cwd,
        &'static CreatedAt,
        &'static RemoteSessionDetails,
    ),
    With<RemoteSessionItem>,
>;

fn open(
    mut requests: MessageReader<OpenSession>,
    mut roots: Query<
        (
            Entity,
            &mut MobileRoute,
            &mut SessionGeneration,
            &mut StreamConnected,
        ),
        With<MobileRoot>,
    >,
    sources: Query<(Entity, &ActiveConnectionHandle), With<ConnectionSource>>,
    catalog: SessionCatalogLookup,
    mut chats: Query<(&mut Conversation, &mut Log, &mut LiveTurn), With<ChatRuntime>>,
    mut commands: Commands,
) {
    let Ok((root, mut route, mut generation, mut connected)) = roots.single_mut() else {
        return;
    };
    let Ok((source, active_handle)) = sources.single() else {
        return;
    };
    if active_handle.0.is_none() {
        return;
    }
    let Ok((mut conversation, mut log, mut live)) = chats.single_mut() else {
        return;
    };
    for request in requests.read() {
        let target_sid = &request.0;
        let mut matched = None;
        for (entity, parent, id, name, cwd, created, details) in &catalog {
            if parent.parent() == source && id == target_sid {
                matched = Some((entity, details.to_wire(id, name, cwd, created)));
                break;
            }
        }
        let Some((session_entity, wire)) = matched else {
            continue;
        };
        request.open_sheet();
        generation.advance();
        connected.0 = false;
        *route = MobileRoute::Session;
        commands
            .entity(root)
            .remove::<StreamRestartPending>()
            .insert(SelectedSession {
                entity: session_entity,
                session_id: target_sid.clone(),
            });
        *log = Log {
            session_id: Some(target_sid.clone()),
            ..Log::default()
        };
        *live = LiveTurn::default();
        *conversation = Conversation {
            status: wire.status.clone(),
            approval: wire.approval.clone(),
            session: Some(wire),
        };
    }
}

#[allow(clippy::type_complexity)]
fn leave(
    mut requests: MessageReader<LeaveSession>,
    mut invalidated: MessageReader<SourceInvalidated>,
    mut roots: Query<
        (
            Entity,
            &mut MobileRoute,
            &mut SessionGeneration,
            &mut StreamConnected,
            Option<&SelectedSession>,
        ),
        With<MobileRoot>,
    >,
    mut chats: Query<(&mut Conversation, &mut Log, &mut LiveTurn), With<ChatRuntime>>,
    mut commands: Commands,
) {
    let should_leave = requests.read().count() > 0 || invalidated.read().count() > 0;
    if !should_leave {
        return;
    }
    let Ok((root, mut route, mut generation, mut connected, selected)) = roots.single_mut() else {
        return;
    };
    let had_selected = selected.is_some();
    generation.advance();
    connected.0 = false;
    *route = MobileRoute::Start;
    commands
        .entity(root)
        .remove::<SelectedSession>()
        .remove::<StreamRestartPending>();
    if let Ok((mut conversation, mut log, mut live)) = chats.single_mut() {
        *conversation = Conversation::default();
        *log = Log::default();
        *live = LiveTurn::default();
    }
    if had_selected {
        LeaveSession.close_sheet();
    }
}

fn restart(
    mut requests: MessageReader<RestartSession>,
    mut roots: Query<
        (
            Entity,
            &mut SessionGeneration,
            &mut StreamConnected,
            Option<&SelectedSession>,
        ),
        With<MobileRoot>,
    >,
    sources: Query<&ActiveConnectionHandle, With<ConnectionSource>>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok((root, mut generation, mut connected, selected)) = roots.single_mut() else {
        return;
    };
    if selected.is_none() {
        return;
    }
    let Ok(active_handle) = sources.single() else {
        return;
    };
    if active_handle.0.is_none() {
        return;
    }
    generation.advance();
    connected.0 = false;
    commands.entity(root).insert(StreamRestartPending);
}
