#![allow(non_snake_case, clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
pub use host::StartPlugin;

#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity};

#[cfg(feature = "host")]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod event;

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(feature = "host")]
mod host;

#[cfg(feature = "host")]
mod branches;

#[cfg(feature = "host")]
mod workspace;

pub mod roster;

#[cfg(feature = "host")]
#[derive(Component, Clone, Copy, Debug)]
pub struct StartInlineTransition {
    pub webview: Entity,
    pub navigation: Option<vmux_ecs::PageOpenId>,
}

#[cfg(feature = "host")]
#[derive(Component)]
pub struct StartInlineTransitionView;
