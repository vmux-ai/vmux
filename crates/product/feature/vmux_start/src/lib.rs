#![allow(non_snake_case, clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(all(not(target_os = "ios"), feature = "ui"))]
pub use host::StartPlugin;

#[cfg(not(target_os = "ios"))]
use bevy_ecs::prelude::{Component, Entity};

#[cfg_attr(not(feature = "ui"), allow(dead_code))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod event;

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(all(not(target_os = "ios"), feature = "ui"))]
mod host;

#[cfg(all(not(target_os = "ios"), feature = "ui"))]
mod branches;

#[cfg(all(not(target_os = "ios"), feature = "ui"))]
mod workspace;

pub mod roster;

#[cfg(not(target_os = "ios"))]
#[derive(Component, Clone, Copy, Debug)]
pub struct StartInlineTransition {
    pub webview: Entity,
    pub navigation: Option<vmux_ecs::PageOpenId>,
}

#[cfg(not(target_os = "ios"))]
#[derive(Component)]
pub struct StartInlineTransitionView;
