use std::collections::BTreeSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Default)]
pub struct RouterPlugin;

impl Plugin for RouterPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NavigateRequest>()
            .add_message::<NavigateBackRequest>()
            .add_message::<NavigateForwardRequest>()
            .add_message::<RoutePreloadRequest>()
            .add_message::<RoutePreloaded>()
            .add_message::<RouteChanged>()
            .configure_sets(
                Update,
                (RouterSet::Navigate, RouterSet::Traverse, RouterSet::Preload).chain(),
            )
            .add_systems(Update, navigate.in_set(RouterSet::Navigate))
            .add_systems(
                Update,
                (navigate_back, navigate_forward)
                    .chain()
                    .in_set(RouterSet::Traverse),
            )
            .add_systems(Update, preload.in_set(RouterSet::Preload));
    }
}

#[vmux_ecs::system_set]
pub enum RouterSet {
    Navigate,
    Traverse,
    Preload,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RouteOutletStatus {
    #[default]
    Ready,
    Loading,
    NotFound,
    Error(String),
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct NavRouteState {
    pub active_path: String,
    pub history: Vec<String>,
    pub history_index: usize,
    pub status: RouteOutletStatus,
    pub preloaded: BTreeSet<String>,
}

impl Default for NavRouteState {
    fn default() -> Self {
        Self {
            active_path: "/".to_string(),
            history: vec!["/".to_string()],
            history_index: 0,
            status: RouteOutletStatus::Ready,
            preloaded: BTreeSet::new(),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct NavigateRequest {
    pub router: Entity,
    pub path: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigateBackRequest {
    pub router: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigateForwardRequest {
    pub router: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RoutePreloadRequest {
    pub router: Entity,
    pub path: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RoutePreloaded {
    pub router: Entity,
    pub path: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RouteChanged {
    pub router: Entity,
    pub previous: String,
    pub current: String,
}

fn navigate(
    mut requests: MessageReader<NavigateRequest>,
    mut routers: Query<&mut NavRouteState>,
    mut changed: MessageWriter<RouteChanged>,
) {
    for request in requests.read() {
        if request.path.is_empty() {
            continue;
        }
        let Ok(mut state) = routers.get_mut(request.router) else {
            continue;
        };
        if !state.history.is_empty() && state.active_path == request.path {
            continue;
        }
        let previous = state.active_path.clone();
        if !state.history.is_empty() {
            let keep = state
                .history_index
                .saturating_add(1)
                .min(state.history.len());
            state.history.truncate(keep);
        }
        state.history.push(request.path.clone());
        state.history_index = state.history.len().saturating_sub(1);
        state.active_path = request.path.clone();
        state.status = RouteOutletStatus::Ready;
        changed.write(RouteChanged {
            router: request.router,
            previous,
            current: request.path.clone(),
        });
    }
}

fn navigate_back(
    mut requests: MessageReader<NavigateBackRequest>,
    mut routers: Query<&mut NavRouteState>,
    mut changed: MessageWriter<RouteChanged>,
) {
    for request in requests.read() {
        let Ok(mut state) = routers.get_mut(request.router) else {
            continue;
        };
        if state.history.is_empty() || state.history_index == 0 {
            continue;
        }
        let current_index = state
            .history_index
            .min(state.history.len().saturating_sub(1));
        if current_index == 0 {
            continue;
        }
        let next_index = current_index - 1;
        let Some(next_path) = state.history.get(next_index).cloned() else {
            continue;
        };
        let previous = state.active_path.clone();
        state.history_index = next_index;
        state.active_path = next_path.clone();
        state.status = RouteOutletStatus::Ready;
        changed.write(RouteChanged {
            router: request.router,
            previous,
            current: next_path,
        });
    }
}

fn navigate_forward(
    mut requests: MessageReader<NavigateForwardRequest>,
    mut routers: Query<&mut NavRouteState>,
    mut changed: MessageWriter<RouteChanged>,
) {
    for request in requests.read() {
        let Ok(mut state) = routers.get_mut(request.router) else {
            continue;
        };
        let next_index = state.history_index.saturating_add(1);
        let Some(next_path) = state.history.get(next_index).cloned() else {
            continue;
        };
        let previous = state.active_path.clone();
        state.history_index = next_index;
        state.active_path = next_path.clone();
        state.status = RouteOutletStatus::Ready;
        changed.write(RouteChanged {
            router: request.router,
            previous,
            current: next_path,
        });
    }
}

fn preload(
    mut requests: MessageReader<RoutePreloadRequest>,
    mut routers: Query<&mut NavRouteState>,
    mut preloaded: MessageWriter<RoutePreloaded>,
) {
    for request in requests.read() {
        if request.path.is_empty() {
            continue;
        }
        let Ok(mut state) = routers.get_mut(request.router) else {
            continue;
        };
        if state.preloaded.insert(request.path.clone()) {
            preloaded.write(RoutePreloaded {
                router: request.router,
                path: request.path.clone(),
            });
        }
    }
}
