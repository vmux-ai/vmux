use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_api::page_metadata::ActiveTask;

pub use crate::address::{AddressContribution, AddressIntentRequest};
pub use crate::component::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveTaskProjection(pub ActiveTask);

#[derive(Message, Debug, Clone)]
pub struct SettingsPageSpawnRequest {
    pub target_stack: Entity,
}

#[derive(Message, Debug, Clone)]
pub struct SpacesPageSpawnRequest {
    pub target_stack: Entity,
}
