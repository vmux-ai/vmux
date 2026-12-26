use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::session::Session;
use vmux_ecs::session::remote::{ChatModeStateChanged, ChatModelStateChanged};
use vmux_ecs::session::surface::{SessionView, SessionViews};
use vmux_ecs::{EntityTarget, UiPageReady};

use crate::host::acp::config_projection::AcpConfigProjection;
use crate::host::runtime::AcpSessionConfigState;

pub(super) struct SurfacePlugin;

impl bevy_app::prelude::Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(sync_page_model_state)
            .add_systems(Update, (push_state_to_page, remove_state));
    }
}

fn push_state_to_page(
    sessions: Populated<Entity, (With<Session>, Changed<AcpSessionConfigState>)>,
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
    trigger: On<UiPageReady>,
    targets: SessionViews,
    projection: AcpConfigProjection,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let Some((model, mode)) = projection.get(session) else {
        return;
    };
    commands.trigger(ChatModelStateChanged::new(webview, model));
    commands.trigger(ChatModeStateChanged::new(webview, mode));
}
