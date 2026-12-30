use std::collections::HashSet;

use bevy_ecs::prelude::{ChildOf, Component, Entity, EntityEvent, Query, Resource, With, World};
use bevy_ecs::system::{Command, SystemParam};
use bevy_window::{PrimaryWindow, Window};
use vmux_ecs::{FilePath, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision};
use vmux_flex::{ComputedNode, LogicalComputedNode};

use crate::Page;

#[vmux_macro::system_set]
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

#[derive(Component, Clone, Default)]
pub struct PageHostConfig {
    pub appearance: PageAppearance,
    pub stylesheet: Option<String>,
    pub asset_directory: Option<FilePath>,
}

impl PageHostConfig {
    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.asset_directory = Some(directory.into());
        self
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct BackendMode(pub(super) bool);

#[derive(Resource, Default)]
pub(super) struct RegisteredPermissions(
    pub(super) HashSet<(&'static str, &'static str, bool, &'static [&'static str])>,
);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(
    UiIpcGeneration,
    UiIpcNavigationRevision,
    UiIpcEpoch,
    PageLifecycle,
    PageAppearance,
    PageBounds
)]
pub struct HostedPage {
    pub url: &'static str,
    pub document_url: &'static str,
    pub title: &'static str,
    pub owns_subtree: bool,
    pub permissions: &'static [&'static str],
}

impl HostedPage {
    pub const fn new(page: &'static Page) -> Self {
        Self {
            url: page.url,
            document_url: page.document_url(),
            title: page.title,
            owns_subtree: page.owns_subtree,
            permissions: page.permissions,
        }
    }
}

pub struct AttachHostedPage {
    pub entity: Entity,
    pub page: &'static Page,
}

impl Command for AttachHostedPage {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity.insert(HostedPage::new(self.page));
            if !world.contains_non_send::<crate::PageCatalog>() {
                world.init_non_send::<crate::PageCatalog>();
            }
            world
                .non_send_mut::<crate::PageCatalog>()
                .hosted
                .insert(self.entity, self.page);
        }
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

    #[cfg(native_host)]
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

impl From<&Window> for PageBounds {
    fn from(window: &Window) -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            width: window.resolution.width().max(1.0),
            height: window.resolution.height().max(1.0),
        }
    }
}

impl From<&ComputedNode> for PageBounds {
    fn from(node: &ComputedNode) -> Self {
        let logical = LogicalComputedNode::from(node).0;
        let min = vmux_flex::NodeRect::from(logical).min();
        Self {
            left: min.x,
            top: min.y,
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
