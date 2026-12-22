use bevy_ecs::prelude::{Component, Entity, Message};
use serde::{Deserialize, Serialize};

#[derive(
    Component, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct DisplayId(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayName(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DisplayScaleFactor(pub f32);

impl Default for DisplayScaleFactor {
    fn default() -> Self {
        Self(1.0)
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrimaryDisplay;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DisplayRefreshRate(pub Option<f32>);

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshDisplaysRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DisplayConnected {
    pub id: DisplayId,
    pub entity: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DisplayChanged {
    pub id: DisplayId,
    pub entity: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DisplayDisconnected {
    pub id: DisplayId,
}
