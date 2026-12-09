use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::EntityTarget;
use vmux_ecs::page::PageReady;
use vmux_session::Session;
use vmux_session::host::{ChatModeStateChanged, ChatModelStateChanged, SessionView, SessionViews};

use crate::host::acp::config_projection::AcpConfigProjection;
use crate::host::runtime::AcpSessionConfigState;

pub(super) struct SurfacePlugin;

impl bevy::prelude::Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(sync_page_model_state)
            .add_systems(Update, (push_state_to_page, remove_state));
    }
}

fn push_state_to_page(
    sessions: Query<Entity, (With<Session>, Changed<AcpSessionConfigState>)>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    chat_views: Query<(), With<SessionView>>,
    projection: AcpConfigProjection,
    mut commands: Commands,
) {
    for session in &sessions {
        let Some((model, mode)) = projection.get(session) else {
            continue;
        };
        for (target, children) in &stacks {
            if vmux_ecs::EntityTargetOps(*target).entity() != session {
                continue;
            }
            for webview in children
                .iter()
                .filter(|entity| chat_views.contains(*entity))
            {
                commands.trigger(ChatModelStateChanged::new(webview, model.clone()));
                commands.trigger(ChatModeStateChanged::new(webview, mode.clone()));
            }
        }
    }
}

fn remove_state(
    mut removed: RemovedComponents<AcpSessionConfigState>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    chat_views: Query<(), With<SessionView>>,
    projection: AcpConfigProjection,
    mut commands: Commands,
) {
    for session in removed.read() {
        let Some((model, mode)) = projection.get(session) else {
            continue;
        };
        for (target, children) in &stacks {
            if vmux_ecs::EntityTargetOps(*target).entity() != session {
                continue;
            }
            for webview in children
                .iter()
                .filter(|entity| chat_views.contains(*entity))
            {
                commands.trigger(ChatModelStateChanged::new(webview, model.clone()));
                commands.trigger(ChatModeStateChanged::new(webview, mode.clone()));
            }
        }
    }
}

fn sync_page_model_state(
    trigger: On<UiInput<PageReady>>,
    targets: SessionViews,
    projection: AcpConfigProjection,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let Some((model, mode)) = projection.get(session) else {
        return;
    };
    commands.trigger(ChatModelStateChanged::new(webview, model));
    commands.trigger(ChatModeStateChanged::new(webview, mode));
}
