pub use external_surface::{
    ActivateExternalSurface, CloseExternalSurface, CloseExternalSurfacePane,
    ConfigureExternalSurface, ExternalAppId, ExternalSurfaceBounds, ExternalSurfaceId,
    ExternalSurfaceKind, ExternalSurfacePane, ExternalSurfacePlugin, ExternalSurfaceSet,
    ExternalSurfaceState, FullscreenSurfaceRequest, MapExternalSurface, UnmapExternalSurface,
    UpdateExternalSurfaceAppId, UpdateExternalSurfaceTitle,
};
#[cfg(feature = "geometry")]
pub use geometry::{
    PaneBundle, PaneSplitApplied, PaneSplitBundle, PaneSplitGaps, PaneSplitGapsApplied,
    PaneSplitNode,
};
pub use hierarchy::Hierarchy;
pub use modal::{
    CloseOverlay, DismissOutsideOverlay, DismissTopOverlay, MoveOverlay, OpenOverlay, Overlay,
    OverlayAlign, OverlayBehavior, OverlayBounds, OverlayClosed, OverlayEdge, OverlayId,
    OverlayInset, OverlayLayer, OverlayOpen, OverlayPlacement, OverlayPlugin, OverlayPreviousFocus,
    OverlaySet, OverlaySize, OverlayViewport, ResizeOverlay, ViewportAnchor,
};
pub use pane::PANE_GAP_PX;
#[cfg(feature = "store")]
pub use pane_store::{Schema as PaneStore, StorePlugin};
pub use side_panel::{
    ResizeSidePanel, SetSidePanelMode, SetSidePanelOpen, SidePanel, SidePanelChanged,
    SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelPlugin, SidePanelSet, SidePanelSize,
    ToggleSidePanel,
};
pub use topology::{
    LayoutPlugin, LeafPane, Pane, PaneId, PaneSet, PaneSize, PaneSplit, PaneSplitDirection,
    SelectRequest, SelectionChanged, SpawnSeq,
};
pub use workspace::{
    SelectWorkspaceStack, SelectWorkspaceTab, TogglePaneZoom, WorkspacePlugin, WorkspaceSet,
    WorkspaceStack, WorkspaceStackId, WorkspaceStackSelected, WorkspaceTab, WorkspaceTabId,
    WorkspaceTabSelected, WorkspaceZoomed,
};

mod external_surface;
#[cfg(feature = "geometry")]
mod geometry;
mod hierarchy;
mod modal;
mod pane;
#[cfg(feature = "store")]
mod pane_store;
mod side_panel;
mod topology;
mod workspace;

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            std::any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<crate::OverlayPreviousFocus>(&mut world);
    }
}
