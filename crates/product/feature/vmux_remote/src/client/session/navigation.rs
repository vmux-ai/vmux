use bevy_app::{App, Plugin as BevyPlugin, PreUpdate, Startup};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::name::Name;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query};
use vmux_api::session::SessionId;
use vmux_ecs::{CreatedAt, Cwd, Order};
use vmux_session::host::{ChatRuntime, Conversation, LiveTurn, Log, LogSession};
use vmux_ui::nav::{DeclareTab, GoBack, NavigationSnapshot, PopToRoot, PushRoute};

use super::{
    CloseTeam, LeaveScreen, LeaveSession, MobileRoute, OpenSession, OpenTeam, RestartSession,
    SelectedSession, SessionAdmitPhase, SessionClosed, SessionGeneration, SessionInvalidateSet,
    SessionOpened, StreamConnected, StreamRestartPending, SwitchTabIntent,
};
use crate::client::catalog::{RemoteSessionDetails, RemoteSessionItem};
use crate::client::connection::{
    ActiveConnectionHandle, ConnectionSource, MobileRoot, SourceInvalidated,
};
use crate::client::io::{ResetConnectionJob, ResetConnectionReceipt};
use crate::client::presentation::MobileScreenRoute;
use crate::client::{InvalidateSet, ProjectSet};

pub(super) struct SessionNavigationPlugin;

impl BevyPlugin for SessionNavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, declare_tab)
            .add_systems(
                PreUpdate,
                (admit_switch_tab, admit_team, admit_leave_screen)
                    .chain()
                    .in_set(SessionAdmitPhase::Navigation),
            )
            .add_systems(
                PreUpdate,
                (leave, open, restart, reap_idle_resets)
                    .chain()
                    .in_set(InvalidateSet)
                    .in_set(SessionInvalidateSet),
            )
            .add_systems(PreUpdate, sync.in_set(ProjectSet));
    }
}

fn declare_tab(mut tabs: MessageWriter<DeclareTab<MobileScreenRoute>>) {
    tabs.write(DeclareTab {
        host: None,
        id: "remote".to_string(),
        order: 0,
        root: MobileScreenRoute::Start,
    });
}

fn sync(
    roots: Query<(&MobileRoute, &NavigationSnapshot<MobileScreenRoute>), With<MobileRoot>>,
    mut pushes: MessageWriter<PushRoute<MobileScreenRoute>>,
    mut backs: MessageWriter<GoBack>,
    mut resets: MessageWriter<PopToRoot>,
) {
    let Ok((route, snapshot)) = roots.single() else {
        return;
    };
    let target = match route {
        MobileRoute::Start => MobileScreenRoute::Start,
        MobileRoute::Session => MobileScreenRoute::Session,
        MobileRoute::Team => MobileScreenRoute::Team,
    };
    if snapshot.current == Some(target) {
        return;
    }
    match target {
        MobileScreenRoute::Start => {
            if snapshot.depth > 0 {
                resets.write(PopToRoot::default());
            }
        }
        MobileScreenRoute::Session => {
            let previous = snapshot
                .trail
                .len()
                .checked_sub(2)
                .and_then(|idx| snapshot.trail.get(idx))
                .copied();
            if previous == Some(MobileScreenRoute::Session) {
                backs.write(GoBack::default());
            } else {
                pushes.write(PushRoute {
                    host: None,
                    route: target,
                });
            }
        }
        MobileScreenRoute::Team => {
            pushes.write(PushRoute {
                host: None,
                route: target,
            });
        }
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
    mut chats: Query<(Entity, &mut Conversation, &mut Log, &mut LiveTurn), With<ChatRuntime>>,
    mut opened: MessageWriter<SessionOpened>,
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
    let Ok((chat_entity, mut conversation, mut log, mut live)) = chats.single_mut() else {
        return;
    };
    for request in requests.read() {
        let target_sid = &request.0;
        let mut matched = None;
        for (entity, parent, id, name, cwd, created, details) in &catalog {
            if parent.parent() == source && id == target_sid {
                matched = Some((
                    entity,
                    vmux_api::session::RemoteSession::from(crate::client::catalog::SessionWire {
                        details,
                        id,
                        name,
                        cwd,
                        created_at: created,
                    }),
                ));
                break;
            }
        }
        let Some((session_entity, wire)) = matched else {
            continue;
        };
        opened.write(SessionOpened(target_sid.clone()));
        generation.0 = generation.0.wrapping_add(1).max(1);
        connected.0 = false;
        *route = MobileRoute::Session;
        commands
            .entity(root)
            .remove::<StreamRestartPending>()
            .insert(SelectedSession(session_entity));
        commands
            .entity(chat_entity)
            .insert(LogSession(session_entity));
        *log = Log::default();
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
    mut chats: Query<(Entity, &mut Conversation, &mut Log, &mut LiveTurn), With<ChatRuntime>>,
    mut closed: MessageWriter<SessionClosed>,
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
    generation.0 = generation.0.wrapping_add(1).max(1);
    connected.0 = false;
    *route = MobileRoute::Start;
    commands
        .entity(root)
        .remove::<SelectedSession>()
        .remove::<StreamRestartPending>();
    if let Ok((chat_entity, mut conversation, mut log, mut live)) = chats.single_mut() {
        *conversation = Conversation::default();
        *log = Log::default();
        *live = LiveTurn::default();
        commands.entity(chat_entity).remove::<LogSession>();
    }
    if had_selected {
        closed.write(SessionClosed);
    }
}

#[derive(Component)]
struct IdleTransportReset;

fn reap_idle_resets(
    completed: Query<Entity, (With<IdleTransportReset>, With<ResetConnectionReceipt>)>,
    mut commands: Commands,
) {
    for entity in &completed {
        commands.entity(entity).despawn();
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
    pending_resets: Query<(), With<IdleTransportReset>>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok((root, mut generation, mut connected, selected)) = roots.single_mut() else {
        return;
    };
    let Ok(active_handle) = sources.single() else {
        return;
    };
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    if selected.is_none() {
        if pending_resets.is_empty() {
            commands.spawn((IdleTransportReset, ResetConnectionJob { handle }));
        }
        return;
    }
    generation.0 = generation.0.wrapping_add(1).max(1);
    connected.0 = false;
    commands.entity(root).insert(StreamRestartPending);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::RemoteClientDomainPlugin;
    use crate::client::catalog::ReconcileSessions;
    use crate::client::connection::ActiveConnectionHandle;
    use crate::client::io::ConnectionHandle;
    use bevy_app::App;
    use vmux_api::session::{RemoteSession, RemoteStatus};
    use vmux_session::host::{
        Agents, Attach, Attachments, Browsed, Models, PublishComposerEffect, RemoveAttachment,
        Reported, RepublishChatUiState, Submitted,
    };

    fn nav_app() -> App {
        let mut app = App::new();
        app.add_message::<Reported>()
            .add_message::<Submitted>()
            .add_message::<Agents>()
            .add_message::<Models>()
            .add_message::<Browsed>()
            .add_message::<Attach>()
            .add_message::<RemoveAttachment>()
            .add_message::<PublishComposerEffect>()
            .add_message::<RepublishChatUiState>()
            .add_plugins((
                vmux_start::roster::RosterPlugin,
                vmux_team::roster::RosterPlugin,
                RemoteClientDomainPlugin,
            ));
        app.update();
        app.world_mut().spawn((
            ChatRuntime,
            Conversation::default(),
            Log::default(),
            LiveTurn::default(),
            Attachments::default(),
            Models::default(),
            Browsed::default(),
        ));
        let source = app
            .world_mut()
            .query_filtered::<Entity, With<ConnectionSource>>()
            .single(app.world())
            .unwrap();
        app.world_mut()
            .entity_mut(source)
            .insert(ActiveConnectionHandle(Some(ConnectionHandle::fake(1))));
        app.world_mut().write_message(ReconcileSessions {
            source,
            epoch: 1,
            sessions: vec![RemoteSession {
                id: SessionId::new("sid-nav"),
                url: "vmux://sessions/sid-nav".to_string(),
                title: "Nav".to_string(),
                name: "Nav".to_string(),
                runtime: "claude".to_string(),
                model: None,
                cwd: "/tmp".to_string(),
                status: RemoteStatus::Idle,
                approval: None,
                created_at_ms: 1,
            }],
        });
        app.update();
        app
    }

    fn nav_snapshot(app: &mut App) -> NavigationSnapshot<MobileScreenRoute> {
        app.world_mut()
            .query_filtered::<&NavigationSnapshot<MobileScreenRoute>, With<MobileRoot>>()
            .single(app.world())
            .unwrap()
            .clone()
    }

    #[test]
    fn navigation_snapshot_tracks_session_team_and_back_transitions() {
        let mut app = nav_app();
        let initial = nav_snapshot(&mut app);
        assert_eq!(initial.active_tab.as_deref(), Some("remote"));
        assert_eq!(initial.current, Some(MobileScreenRoute::Start));
        assert_eq!(initial.trail, vec![MobileScreenRoute::Start]);
        assert_eq!(initial.depth, 0);

        app.world_mut()
            .write_message(OpenSession(SessionId::new("sid-nav")));
        app.update();
        let in_session = nav_snapshot(&mut app);
        assert_eq!(in_session.current, Some(MobileScreenRoute::Session));
        assert_eq!(
            in_session.trail,
            vec![MobileScreenRoute::Start, MobileScreenRoute::Session]
        );
        assert_eq!(in_session.depth, 1);

        app.world_mut().write_message(OpenTeam);
        app.update();
        let in_team = nav_snapshot(&mut app);
        assert_eq!(in_team.current, Some(MobileScreenRoute::Team));
        assert_eq!(
            in_team.trail,
            vec![
                MobileScreenRoute::Start,
                MobileScreenRoute::Session,
                MobileScreenRoute::Team,
            ]
        );
        assert_eq!(in_team.depth, 2);

        app.world_mut().write_message(CloseTeam);
        app.update();
        let back_to_session = nav_snapshot(&mut app);
        assert_eq!(back_to_session.current, Some(MobileScreenRoute::Session));
        assert_eq!(
            back_to_session.trail,
            vec![MobileScreenRoute::Start, MobileScreenRoute::Session]
        );
        assert_eq!(back_to_session.depth, 1);

        app.world_mut().write_message(LeaveScreen);
        app.update();
        let at_root = nav_snapshot(&mut app);
        assert_eq!(at_root.current, Some(MobileScreenRoute::Start));
        assert_eq!(at_root.trail, vec![MobileScreenRoute::Start]);
        assert_eq!(at_root.depth, 0);

        app.world_mut().write_message(OpenTeam);
        app.update();
        let team_from_start = nav_snapshot(&mut app);
        assert_eq!(
            team_from_start.trail,
            vec![MobileScreenRoute::Start, MobileScreenRoute::Team]
        );
        assert_eq!(team_from_start.depth, 1);

        app.world_mut().write_message(CloseTeam);
        app.update();
        let returned_start = nav_snapshot(&mut app);
        assert_eq!(returned_start.current, Some(MobileScreenRoute::Start));
        assert_eq!(returned_start.trail, vec![MobileScreenRoute::Start]);
        assert_eq!(returned_start.depth, 0);
    }
}
