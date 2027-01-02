use std::collections::HashSet;

use bevy_ecs::prelude::{Component, Entity, EntityEvent, Resource, World};
use bevy_ecs::system::Command;
use bevy_window::Window;
use vmux_ecs::{FilePath, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision};
use vmux_flex::{ComputedNode, LogicalComputedNode};

pub use crate::Appearance;
use crate::{Catalog, Page};

#[vmux_macro::system_set]
pub enum PageHostSet {
    Drain,
    Manage,
    Present,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostMode {
    #[default]
    Auto,
    Headless,
}

#[derive(Component, Clone, Default)]
pub struct HostConfig {
    pub appearance: Appearance,
    pub stylesheet: Option<String>,
    pub asset_directory: Option<FilePath>,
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
    Lifecycle,
    Appearance,
    Bounds
)]
pub struct HostedPage {
    pub url: &'static str,
    pub document_url: &'static str,
    pub title: &'static str,
    pub owns_subtree: bool,
    pub permissions: &'static [&'static str],
}

impl From<&'static Page> for HostedPage {
    fn from(page: &'static Page) -> Self {
        Self {
            url: page.url,
            document_url: page.document_url.unwrap_or(page.url),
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
            entity.insert(HostedPage::from(self.page));
            if !world.contains_non_send::<Catalog>() {
                world.init_non_send::<Catalog>();
            }
            world
                .non_send_mut::<Catalog>()
                .hosted
                .insert(self.entity, self.page);
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Stylesheet(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Root;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl From<&Window> for Bounds {
    fn from(window: &Window) -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            width: window.resolution.width().max(1.0),
            height: window.resolution.height().max(1.0),
        }
    }
}

impl From<&ComputedNode> for Bounds {
    fn from(node: &ComputedNode) -> Self {
        let logical = LogicalComputedNode::from(node).0;
        let min = vmux_flex::NodeRect::from(logical).min;
        Self {
            left: min.x,
            top: min.y,
            width: logical.size.x.max(1.0),
            height: logical.size.y.max(1.0),
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Lifecycle {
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
pub struct ScriptRequest {
    #[event_target]
    pub page: Entity,
    pub script: String,
}

#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct FocusRequest {
    #[event_target]
    pub page: Entity,
}
