#[cfg(feature = "geometry")]
use bevy_app::PostUpdate;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_ecs::types::TypesPlugin;

use crate::{PaneSet, PaneSplitDirection, SelectRequest, SelectionChanged, WorkspaceSet};

use ingress::ExternalSurfaceIngressPlugin;
use sync::ExternalSurfaceSyncPlugin;

mod ingress;
mod sync;

#[vmux_ecs::types(
    ExternalSurfaceId,
    ExternalSurfaceKind,
    ExternalAppId,
    ExternalSurfaceBounds,
    ExternalSurfaceState,
    ExternalSurfacePane
)]
pub struct ExternalSurfacePlugin;

impl Plugin for ExternalSurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TypesPlugin::<Self>::default())
            .add_message::<SelectRequest>()
            .add_message::<SelectionChanged>()
            .add_message::<MapExternalSurface>()
            .add_message::<UnmapExternalSurface>()
            .add_message::<UpdateExternalSurfaceTitle>()
            .add_message::<UpdateExternalSurfaceAppId>()
            .add_message::<RequestExternalSurfaceFullscreen>()
            .add_message::<ActivateExternalSurface>()
            .add_message::<CloseExternalSurfacePane>()
            .add_message::<ConfigureExternalSurface>()
            .add_message::<CloseExternalSurface>()
            .configure_sets(
                Update,
                (
                    ExternalSurfaceSet::Ingress,
                    PaneSet::Select,
                    PaneSet::AfterSelect,
                    ExternalSurfaceSet::Apply,
                    ExternalSurfaceSet::Configure,
                )
                    .chain(),
            )
            .configure_sets(
                Update,
                ExternalSurfaceSet::Ingress.before(WorkspaceSet::Apply),
            )
            .configure_sets(
                Update,
                WorkspaceSet::AfterApply.before(ExternalSurfaceSet::Apply),
            )
            .add_plugins((ExternalSurfaceIngressPlugin, ExternalSurfaceSyncPlugin));
        #[cfg(feature = "geometry")]
        app.configure_sets(
            PostUpdate,
            ExternalSurfaceSet::Geometry
                .after(vmux_flex::LayoutSystems::Layout)
                .before(vmux_flex::LayoutSystems::PostLayout),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalSurfaceSet {
    Ingress,
    Apply,
    Configure,
    #[cfg(feature = "geometry")]
    Geometry,
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct ExternalSurfaceId(pub u64);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub enum ExternalSurfaceKind {
    #[default]
    XdgToplevel,
    XWayland,
}

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct ExternalAppId(pub String);

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component)]
pub struct ExternalSurfaceBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
}

impl Default for ExternalSurfaceBounds {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            scale_factor: 1.0,
        }
    }
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub enum ExternalSurfaceState {
    #[default]
    Mapped,
    Maximized,
    Fullscreen,
    Closing,
}

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct ExternalSurfacePane(pub Entity);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) struct LastConfiguredSurface {
    pub bounds: ExternalSurfaceBounds,
    pub state: ExternalSurfaceState,
    pub activated: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct MapExternalSurface {
    pub surface_id: ExternalSurfaceId,
    pub kind: ExternalSurfaceKind,
    pub title: String,
    pub app_id: ExternalAppId,
    pub parent: Entity,
    pub split_direction: Option<PaneSplitDirection>,
    pub initial_bounds: ExternalSurfaceBounds,
    pub activate: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnmapExternalSurface {
    pub surface_id: ExternalSurfaceId,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct UpdateExternalSurfaceTitle {
    pub surface_id: ExternalSurfaceId,
    pub title: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct UpdateExternalSurfaceAppId {
    pub surface_id: ExternalSurfaceId,
    pub app_id: ExternalAppId,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestExternalSurfaceFullscreen {
    pub surface_id: ExternalSurfaceId,
    pub fullscreen: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivateExternalSurface {
    pub surface_id: ExternalSurfaceId,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseExternalSurfacePane {
    pub pane: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ConfigureExternalSurface {
    pub surface_id: ExternalSurfaceId,
    pub pane: Entity,
    pub bounds: ExternalSurfaceBounds,
    pub state: ExternalSurfaceState,
    pub activated: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseExternalSurface {
    pub surface_id: ExternalSurfaceId,
    pub pane: Entity,
}
