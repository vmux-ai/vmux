use bevy_ecs::prelude::Component;
use dioxus_core::{Element, EventHandler};

pub type LayoutOverlayRenderer = fn() -> Element;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutOverlayFrame {
    pub active_url: String,
    pub active_title: String,
    pub page_kind: String,
    pub left_px: f32,
    pub top_px: f32,
    pub right_px: f32,
    pub bottom_px: f32,
}

#[derive(Clone, Copy)]
pub struct LayoutOverlayActivation(pub EventHandler<bool>);

#[derive(Component, Clone, Copy)]
pub struct RegisteredLayoutOverlay {
    pub id: &'static str,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub render: LayoutOverlayRenderer,
}

impl PartialEq for RegisteredLayoutOverlay {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for RegisteredLayoutOverlay {}

#[derive(Component, Clone, Default, PartialEq, Eq)]
pub struct LayoutOverlaySlots(
    #[allow(unknown_lints, vmux_ecs_ownership)] pub Vec<RegisteredLayoutOverlay>,
);
