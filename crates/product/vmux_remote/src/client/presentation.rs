use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::message::{Message, MessageReader, MessageWriter};
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::Query;
use vmux_api::page::{UiStateEmit, UiStateSnapshot};
use vmux_api::session::SessionId;

use vmux_ecs::TextDraft;

use crate::client::ProjectSet;
use crate::client::catalog::RemoteSessionItem;
use crate::client::connection::{
    AuthStage, ConnectionNotice, ConnectionPairing, ConnectionReachable, ConnectionSource,
    MobileRoot,
};
use crate::client::session::{MobileRoute, SelectedSession, StreamConnected};

pub(crate) struct MobilePresentationPlugin;

impl BevyPlugin for MobilePresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RepublishMobileConnection>()
            .add_message::<RepublishMobileSession>()
            .add_systems(
                PreUpdate,
                (project_connection, project_session).in_set(ProjectSet),
            );
    }
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum MobileAuthStage {
    #[default]
    Loading,
    Paired,
    Unpaired,
}

#[vmux_api::contract(Copy, Default, Eq)]
#[derive(Hash)]
pub enum MobileScreenRoute {
    #[default]
    Start,
    Session,
    Team,
}

impl fmt::Display for MobileScreenRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Start => f.write_str("Start"),
            Self::Session => f.write_str("Session"),
            Self::Team => f.write_str("Team"),
        }
    }
}

#[vmux_api::ui_state(Default, Eq)]
pub struct MobileConnectionUiState {
    pub auth: MobileAuthStage,
    pub pair_url: String,
    pub error: String,
    pub reachable: bool,
    pub pairing: bool,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct MobileSessionUiState {
    pub route: MobileScreenRoute,
    pub selected_sid: String,
    pub connected: bool,
}

#[derive(Message)]
pub(crate) struct RepublishMobileConnection;

#[derive(Message)]
pub(crate) struct RepublishMobileSession;

#[derive(Component, Default)]
pub(crate) struct PublishedConnectionState(Option<u64>);

#[derive(Component, Default)]
pub(crate) struct PublishedSessionState(Option<u64>);

fn project_connection(
    mut republishes: MessageReader<RepublishMobileConnection>,
    sources: Query<
        (
            &AuthStage,
            &TextDraft,
            &ConnectionNotice,
            &ConnectionReachable,
            &ConnectionPairing,
        ),
        With<ConnectionSource>,
    >,
    mut roots: Query<&mut PublishedConnectionState, With<MobileRoot>>,
    mut emits: MessageWriter<UiStateEmit>,
) {
    let force = republishes.read().count() > 0;
    let Ok((auth, draft, notice, reachable, pairing)) = sources.single() else {
        return;
    };
    let Ok(mut published) = roots.single_mut() else {
        return;
    };
    let next = MobileConnectionUiState {
        auth: match auth {
            AuthStage::Loading => MobileAuthStage::Loading,
            AuthStage::Paired => MobileAuthStage::Paired,
            AuthStage::Unpaired => MobileAuthStage::Unpaired,
        },
        pair_url: draft.0.clone(),
        error: notice.0.clone(),
        reachable: reachable.0,
        pairing: pairing.0,
    };
    let Ok(emit) = UiStateEmit::try_from(UiStateSnapshot(&next)) else {
        return;
    };
    let mut hasher = DefaultHasher::new();
    emit.bytes.hash(&mut hasher);
    let digest = hasher.finish();
    if force || published.0 != Some(digest) {
        published.0 = Some(digest);
        emits.write(emit);
    }
}

fn project_session(
    mut republishes: MessageReader<RepublishMobileSession>,
    mut roots: Query<
        (
            &MobileRoute,
            &StreamConnected,
            Option<&SelectedSession>,
            &mut PublishedSessionState,
        ),
        With<MobileRoot>,
    >,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    mut emits: MessageWriter<UiStateEmit>,
) {
    let force = republishes.read().count() > 0;
    let Ok((route, connected, selected, mut published)) = roots.single_mut() else {
        return;
    };
    let next = MobileSessionUiState {
        route: match route {
            MobileRoute::Start => MobileScreenRoute::Start,
            MobileRoute::Session => MobileScreenRoute::Session,
            MobileRoute::Team => MobileScreenRoute::Team,
        },
        selected_sid: selected
            .and_then(|selected| sessions.get(selected.0).ok())
            .map(|session_id| session_id.0.clone())
            .unwrap_or_default(),
        connected: connected.0,
    };
    let Ok(emit) = UiStateEmit::try_from(UiStateSnapshot(&next)) else {
        return;
    };
    let mut hasher = DefaultHasher::new();
    emit.bytes.hash(&mut hasher);
    let digest = hasher.finish();
    if force || published.0 != Some(digest) {
        published.0 = Some(digest);
        emits.write(emit);
    }
}
