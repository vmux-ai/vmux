#[cfg(feature = "host")]
pub use host::{
    AgentInvokeCommand, Browser, BrowserGoBackRequest, BrowserGoForwardRequest,
    BrowserNavigateRequest, CloseRequiresConfirmation, CloseStackReason, CloseStackRequest,
    CommandToolPlugin, ContributedCommandChosen, ErrorPage, Header, HostedPageBundle,
    LauncherDismissRequest, LayoutCef, LayoutCefBundle, LayoutCefPlugin, LayoutCefStateSet,
    LayoutRestoreCommitted, LayoutRestoreRequest, LayoutRuntimePlugin, LayoutStoreSet,
    LayoutUiStateUpdates, Loading, NavigationState, Open, OpenBesideRequest, OpenInNewStackRequest,
    PendingWebviewReveal, ReloadRevision, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    TerminalLayoutSpawnRequest, active, active_pane, apply, archive, cef, command_tool,
    hosted_page, overlay, page_context, page_slot, pane, placement, plugin, presentation, profile,
    projection, side_sheet, snapshot, space, stack, state_source, tab, target, toggle, tool,
    warm_page, window, workspace_snapshot_publish, worktree, zen_peek,
};
#[cfg(feature = "host")]
pub use vmux_contract::LayoutStartupSet;
pub use vmux_layout::{
    Hierarchy, LayoutPlugin, LeafPane, PANE_GAP_PX, Pane, PaneId, PaneSet, PaneSize, PaneSplit,
    PaneSplitDirection, SelectRequest, SelectionChanged, SpawnSeq,
};
#[cfg(feature = "geometry")]
pub use vmux_layout::{
    PaneBundle, PaneSplitApplied, PaneSplitBundle, PaneSplitGaps, PaneSplitGapsApplied,
    PaneSplitNode,
};

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub struct Feature;

#[cfg(feature = "contracts")]
pub mod event;
#[cfg(feature = "contracts")]
pub mod protocol;
#[cfg(feature = "contracts")]
pub mod state;

#[cfg(all(ui, feature = "ui"))]
pub mod ui;

#[cfg(feature = "settings")]
pub mod settings;

#[cfg(feature = "host")]
pub mod host;
#[cfg(any(feature = "host", all(ui, feature = "ui")))]
mod platform;

#[cfg(all(test, feature = "host"))]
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

        assert_sparse_set::<crate::Open>(&mut world);
        assert_sparse_set::<crate::CloseRequiresConfirmation>(&mut world);
        assert_sparse_set::<crate::Loading>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfacePaintReady>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfacePresentationReady>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfaceTransitionReady>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfaceHandoffFailed>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfaceBlocked>(&mut world);
        assert_sparse_set::<crate::hosted_page::SurfaceInteractionRestore>(&mut world);
        assert_sparse_set::<crate::hosted_page::RetiredSurface>(&mut world);
        assert_sparse_set::<crate::pane::PaneHoverCooldown>(&mut world);
        assert_sparse_set::<crate::pane::PendingCursorWarp>(&mut world);
        assert_sparse_set::<crate::pane::PendingPaneClose>(&mut world);
        assert_sparse_set::<crate::pane::ForcePaneClose>(&mut world);
        assert_sparse_set::<crate::pane::SynchronizePanes>(&mut world);
        assert_sparse_set::<crate::pane::PaneDrag>(&mut world);
        assert_sparse_set::<crate::pane::SideSheetCardCollapsed>(&mut world);
        assert_sparse_set::<crate::side_sheet::SideSheetPaneExpanded>(&mut world);
        assert_sparse_set::<crate::space::CurrentSpace>(&mut world);
        assert_sparse_set::<crate::toggle::UrlBarHidden>(&mut world);
        assert_sparse_set::<crate::toggle::LayoutHidden>(&mut world);
        assert_sparse_set::<crate::presentation::Retiring>(&mut world);
        assert_sparse_set::<crate::worktree::TabWorktreePending>(&mut world);
        assert_sparse_set::<crate::PendingWebviewReveal>(&mut world);
        assert_sparse_set::<crate::pane::Zoomed>(&mut world);
    }
}
