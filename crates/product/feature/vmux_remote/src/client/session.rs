use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::message::Message;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use vmux_api::session::SessionId;

use crate::client::AdmitSet;
use launch::SessionLaunchPlugin;
use navigation::SessionNavigationPlugin;

mod launch;
mod navigation;

pub(crate) struct MobileSessionPlugin;

impl BevyPlugin for MobileSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenSession>()
            .add_message::<LeaveSession>()
            .add_message::<SessionOpened>()
            .add_message::<SessionClosed>()
            .add_message::<RestartSession>()
            .add_message::<OpenTeam>()
            .add_message::<CloseTeam>()
            .add_message::<LeaveScreen>()
            .add_message::<SwitchTabIntent>()
            .add_message::<StartChatRequest>()
            .configure_sets(
                PreUpdate,
                (SessionAdmitPhase::Navigation, SessionAdmitPhase::Launch)
                    .chain()
                    .in_set(AdmitSet),
            )
            .add_plugins((SessionNavigationPlugin, SessionLaunchPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SessionInvalidateSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SessionAdmitPhase {
    Navigation,
    Launch,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MobileRoute {
    #[default]
    Start,
    Session,
    Team,
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
#[relationship(relationship_target = SelectedByRoots)]
pub(crate) struct SelectedSession(pub(crate) Entity);

#[derive(Component)]
#[relationship_target(relationship = SelectedSession)]
pub(crate) struct SelectedByRoots(Vec<Entity>);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SessionGeneration(pub(crate) u64);

#[derive(Component, Default)]
pub(crate) struct StreamConnected(pub(crate) bool);

#[derive(Component)]
pub(crate) struct StreamRestartPending;

#[derive(Message)]
pub struct OpenSession(pub SessionId);

#[derive(Message)]
pub struct LeaveSession;

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct SessionOpened(pub SessionId);

#[derive(Message, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SessionClosed;

#[derive(Message)]
pub struct RestartSession;

#[derive(Message)]
pub struct OpenTeam;

#[derive(Message)]
pub struct CloseTeam;

#[derive(Message)]
pub struct LeaveScreen;

#[derive(Message)]
pub(crate) struct SwitchTabIntent {
    pub(crate) index: usize,
}

#[derive(Message)]
pub(crate) struct StartChatRequest {
    pub(crate) text: String,
    pub(crate) agent_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy_app::App;
    use bevy_ecs::entity::Entity;
    use bevy_ecs::query::With;
    use bevy_ecs::relationship::RelationshipTarget;
    use bevy_window::AppLifecycle;
    use vmux_api::session::{RemoteSession, RemoteStatus, SessionId};
    use vmux_ecs::time::Clock;
    use vmux_session::host::{
        Agents, Attach, Attachments, Browsed, ChatRuntime, Conversation, LiveTurn, Log, Models,
        PublishComposerEffect, RemoveAttachment, Reported, RepublishChatUiState, Submitted,
    };

    use super::{OpenSession, SelectedByRoots, SelectedSession};
    use crate::client::RemoteClientDomainPlugin;
    use crate::client::catalog::ReconcileSessions;
    use crate::client::connection::{ActiveConnectionHandle, ConnectionSource};
    use crate::client::io::{
        ConnectionHandle, OpenStreamJob, OpenStreamReceipt, ReadStreamEventJob, StreamCancel,
        StreamHandle,
    };
    use crate::client::runtime::RuntimeHandle;
    use crate::client::stream::{SessionStreams, StreamSession};

    #[test]
    fn despawning_remote_session_item_clears_selected_session_and_cancels_stream() {
        vmux_ui::i18n::Locale::from("en-US").make_current();
        let mut app = App::new();
        app.insert_resource(Clock::fake(1_000))
            .add_message::<Reported>()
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
        app.world_mut().spawn((
            ChatRuntime,
            Conversation::default(),
            Log::default(),
            LiveTurn::default(),
            Attachments::default(),
            Models::default(),
            Browsed::default(),
        ));
        let runtime = RuntimeHandle::from_app(app);
        runtime.report_lifecycle(AppLifecycle::Running);
        runtime.update();
        runtime.with_world_mut(|world| {
            let source = world
                .query_filtered::<Entity, With<ConnectionSource>>()
                .single(world)
                .unwrap();
            world
                .entity_mut(source)
                .insert(ActiveConnectionHandle(Some(ConnectionHandle::fake(1))));
            world.write_message(ReconcileSessions {
                source,
                epoch: 1,
                sessions: vec![RemoteSession {
                    id: SessionId::new("sid-drop"),
                    url: "vmux://sessions/sid-drop".to_string(),
                    title: "drop".to_string(),
                    name: "drop".to_string(),
                    runtime: "claude".to_string(),
                    model: None,
                    cwd: "/tmp".to_string(),
                    status: RemoteStatus::Idle,
                    approval: None,
                    created_at_ms: 1,
                }],
            });
        });
        runtime.update();

        runtime.send(OpenSession(SessionId::new("sid-drop")));
        runtime.update();

        let open = runtime.with_world_mut(|world| {
            world
                .query_filtered::<Entity, With<OpenStreamJob>>()
                .single(world)
                .unwrap()
        });
        runtime.with_world_mut(|world| {
            world
                .entity_mut(open)
                .remove::<OpenStreamJob>()
                .insert(OpenStreamReceipt(Ok(StreamHandle::fake())));
        });
        runtime.update();

        let (session_entity, cancel) = runtime.with_world_mut(|world| {
            let session = world.query::<&SelectedSession>().single(world).unwrap().0;
            assert_eq!(world.get::<SelectedByRoots>(session).unwrap().len(), 1);
            assert_eq!(world.get::<SessionStreams>(session).unwrap().len(), 1);
            let read = world
                .query_filtered::<Entity, With<ReadStreamEventJob>>()
                .single(world)
                .unwrap();
            (session, world.get::<StreamCancel>(read).unwrap().clone())
        });

        runtime.with_world_mut(|world| world.despawn(session_entity));

        let (selected_count, stream_count) = runtime.with_world_mut(|world| {
            (
                world.query::<&SelectedSession>().iter(world).count(),
                world.query::<&StreamSession>().iter(world).count(),
            )
        });
        assert_eq!(selected_count, 0);
        assert_eq!(stream_count, 0);

        runtime.update();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let notified = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_millis(50),
                StreamHandle::wait_stream_cancel(&cancel),
            )
            .await
            .is_ok()
        });
        assert!(
            notified,
            "despawning RemoteSessionItem must cancel orphaned stream"
        );
    }
}
