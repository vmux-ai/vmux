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

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub(crate) struct SelectedSession {
    pub(crate) entity: Entity,
    pub(crate) session_id: SessionId,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SessionGeneration(pub(crate) u64);

pub(crate) fn advance_session_generation(generation: &mut SessionGeneration) -> u64 {
    generation.0 = generation.0.wrapping_add(1).max(1);
    generation.0
}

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
