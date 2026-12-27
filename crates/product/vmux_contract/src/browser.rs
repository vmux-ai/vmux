use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message};
use std::time::Instant;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InfrastructureWebview;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetiredInfrastructureWebview(pub Entity);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupWebview;

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PopupBounds {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl TryFrom<(f32, f32, f32, f32)> for PopupBounds {
    type Error = ();

    fn try_from((left, top, width, height): (f32, f32, f32, f32)) -> Result<Self, Self::Error> {
        if !left.is_finite()
            || !top.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return Err(());
        }
        Ok(Self {
            left,
            top,
            width,
            height,
        })
    }
}

#[derive(EntityEvent, Clone, Copy)]
pub struct PopupHideRequest {
    #[event_target]
    pub webview: Entity,
}

#[derive(EntityEvent, Clone)]
pub struct PopupScriptRequest {
    #[event_target]
    pub webview: Entity,
    pub script: String,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct WebviewLoadCompleted {
    pub at: Instant,
    pub webview: Entity,
}
