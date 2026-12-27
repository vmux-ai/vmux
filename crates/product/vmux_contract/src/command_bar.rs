use bevy_ecs::prelude::Component;
use std::time::Instant;
use vmux_api::command_bar::{CommandBarOpenEvent, OpenId};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBar;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CommandBarNativeSize {
    pub width: f32,
    pub height: f32,
    pub shell_left: f32,
    pub shell_top: f32,
    pub shell_width: f32,
    pub shell_height: f32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarPanelActive;

#[derive(Component)]
pub struct PendingCommandBarReveal {
    pub frames: u8,
    pub open_id: OpenId,
    pub payload: Option<CommandBarOpenEvent>,
    pub started_at: Option<Instant>,
    pub last_retry: Option<Instant>,
}
