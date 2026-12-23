use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use bevy_app::{App, Plugin};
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

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisteredLayoutOverlay {
    pub id: &'static str,
}

#[derive(Component, Clone, Default, PartialEq, Eq)]
pub struct LayoutOverlaySlots(pub Vec<&'static str>);

#[derive(Clone, Default)]
pub struct LayoutOverlayRenderers(Rc<RefCell<HashMap<&'static str, LayoutOverlayRenderer>>>);

impl PartialEq for LayoutOverlayRenderers {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl LayoutOverlayRenderers {
    pub fn insert(&self, id: &'static str, render: LayoutOverlayRenderer) {
        self.0.borrow_mut().insert(id, render);
    }

    pub fn get(&self, id: &str) -> Option<LayoutOverlayRenderer> {
        self.0.borrow().get(id).copied()
    }
}

pub struct LayoutOverlayPlugin {
    id: &'static str,
    render: LayoutOverlayRenderer,
}

impl LayoutOverlayPlugin {
    pub const fn new(id: &'static str, render: LayoutOverlayRenderer) -> Self {
        Self { id, render }
    }
}

impl Plugin for LayoutOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<LayoutOverlayRenderers>();
        app.world()
            .non_send::<LayoutOverlayRenderers>()
            .insert(self.id, self.render);
        let already_registered = app
            .world_mut()
            .query::<&RegisteredLayoutOverlay>()
            .iter(app.world())
            .any(|entry| entry.id == self.id);
        if !already_registered {
            app.world_mut()
                .spawn(RegisteredLayoutOverlay { id: self.id });
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}
