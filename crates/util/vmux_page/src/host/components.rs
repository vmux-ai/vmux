use std::collections::HashSet;

use bevy_ecs::prelude::{
    ChildOf, Component, Entity, EntityEvent, Query, Resource, SystemSet, With,
};
use bevy_ecs::system::SystemParam;
use bevy_window::{PrimaryWindow, Window};
use vmux_ecs::{UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision};
use vmux_flex::ComputedNode;

use crate::Page;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageHostSet {
    Drain,
    Manage,
    Present,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageHostMode {
    #[default]
    Auto,
    Headless,
}

#[derive(Resource, Clone, Copy)]
pub(super) struct BackendMode(pub(super) bool);

#[derive(Resource, Default)]
pub(super) struct RegisteredPermissions(pub(super) HashSet<usize>);

#[derive(Component, Clone, Copy)]
#[require(
    UiIpcGeneration,
    UiIpcNavigationRevision,
    UiIpcEpoch,
    PageLifecycle,
    PageAppearance,
    PageBounds
)]
pub struct HostedPage {
    page: &'static Page,
}

impl HostedPage {
    pub const fn new(page: &'static Page) -> Self {
        Self { page }
    }

    pub const fn page(&self) -> &'static Page {
        self.page
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PageStylesheet(pub String);

#[derive(SystemParam)]
pub(super) struct TargetWindows<'w, 's> {
    windows: Query<'w, 's, &'static Window>,
    parents: Query<'w, 's, &'static ChildOf>,
    primary: Query<'w, 's, Entity, With<PrimaryWindow>>,
}

impl TargetWindows<'_, '_> {
    pub(super) fn target(&self, child_of: Option<&ChildOf>, is_root: bool) -> Option<Entity> {
        let mut current = child_of.map(ChildOf::parent);
        while let Some(candidate) = current {
            if self.windows.contains(candidate) {
                return Some(candidate);
            }
            current = self.parents.get(candidate).ok().map(ChildOf::parent);
        }
        if is_root {
            return self.primary.iter().next();
        }
        None
    }

    pub(super) fn get(&self, entity: Entity) -> Option<&Window> {
        self.windows.get(entity).ok()
    }

    #[cfg(all(feature = "native", target_os = "macos"))]
    pub(super) fn contains(&self, entity: Entity) -> bool {
        self.windows.contains(entity)
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageRoot;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct PageBounds {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl PageBounds {
    pub(super) fn from_window(window: &Window) -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            width: window.resolution.width().max(1.0),
            height: window.resolution.height().max(1.0),
        }
    }

    pub(super) fn from_computed(node: &ComputedNode) -> Self {
        let logical = node.to_logical();
        Self {
            left: logical.min().x,
            top: logical.min().y,
            width: logical.size.x.max(1.0),
            height: logical.size.y.max(1.0),
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageAppearance {
    Light,
    #[default]
    Dark,
    System,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PageLifecycle {
    pub mounted: bool,
    pub mount_generation: u64,
    pub navigation_revision: u64,
    pub frames_applied: u64,
    pub ui_events: u64,
    pub host_events: u64,
    pub renders: u64,
    pub scripts_evaluated: u64,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct PageScriptRequest {
    #[event_target]
    pub page: Entity,
    pub script: String,
}

#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct PageFocusRequest {
    #[event_target]
    pub page: Entity,
}
