use bevy_ecs::prelude::{Entity, Message};

pub use crate::address::{AddressContribution, AddressIntentRequest};
pub use crate::component::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};

#[derive(Message, Debug, Clone)]
pub struct SettingsPageSpawnRequest {
    pub target_stack: Entity,
}

#[derive(Message, Debug, Clone)]
pub struct SpacesPageSpawnRequest {
    pub target_stack: Entity,
}
