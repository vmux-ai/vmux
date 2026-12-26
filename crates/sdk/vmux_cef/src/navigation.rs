use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, EntityEvent, NonSend, On};
use bevy_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::core::prelude::{
    BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers, go_back, go_forward, navigate,
    reload_webview, reload_webview_ignore_cache,
};

pub(super) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<RequestGoBack>()
            .register_type::<RequestGoForward>()
            .register_type::<RequestNavigate>()
            .register_type::<RequestReload>()
            .register_type::<RequestReloadIgnoreCache>()
            .add_observer(apply_request_go_back)
            .add_observer(apply_request_go_forward)
            .add_observer(apply_request_navigate)
            .add_observer(apply_request_reload)
            .add_observer(apply_request_reload_ignore_cache);
    }
}

#[derive(Debug, EntityEvent, Copy, Clone, Reflect, Serialize, Deserialize)]
pub struct RequestGoBack {
    #[event_target]
    pub webview: Entity,
}

#[derive(Debug, EntityEvent, Copy, Clone, Reflect, Serialize, Deserialize)]
pub struct RequestGoForward {
    #[event_target]
    pub webview: Entity,
}

#[derive(Debug, EntityEvent, Clone, Reflect, Serialize, Deserialize)]
pub struct RequestNavigate {
    #[event_target]
    pub webview: Entity,
    pub url: String,
}

#[derive(Debug, EntityEvent, Copy, Clone, Reflect, Serialize, Deserialize)]
pub struct RequestReload {
    #[event_target]
    pub webview: Entity,
}

#[derive(Debug, EntityEvent, Copy, Clone, Reflect, Serialize, Deserialize)]
pub struct RequestReloadIgnoreCache {
    #[event_target]
    pub webview: Entity,
}

fn apply_request_go_back(
    trigger: On<RequestGoBack>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if let Some((generation, revision)) = go_back(&browsers, &trigger.webview) {
        commands.entity(trigger.webview).insert((
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(revision),
        ));
    }
}

fn apply_request_go_forward(
    trigger: On<RequestGoForward>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if let Some((generation, revision)) = go_forward(&browsers, &trigger.webview) {
        commands.entity(trigger.webview).insert((
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(revision),
        ));
    }
}

fn apply_request_navigate(
    trigger: On<RequestNavigate>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if let Some((generation, revision)) = navigate(&browsers, &trigger.webview, &trigger.url) {
        commands.entity(trigger.webview).insert((
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(revision),
        ));
    }
}

fn apply_request_reload(
    trigger: On<RequestReload>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if let Some((generation, revision)) = reload_webview(&browsers, &trigger.webview) {
        commands.entity(trigger.webview).insert((
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(revision),
        ));
    }
}

fn apply_request_reload_ignore_cache(
    trigger: On<RequestReloadIgnoreCache>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    if let Some((generation, revision)) = reload_webview_ignore_cache(&browsers, &trigger.webview) {
        commands.entity(trigger.webview).insert((
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(revision),
        ));
    }
}
