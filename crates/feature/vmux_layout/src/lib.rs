#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(feature = "geometry")]
pub use geometry::PaneSplitGaps;
pub use hierarchy::Hierarchy;
pub use modal::{
    CloseOverlay, DismissOutsideOverlay, DismissTopOverlay, MoveOverlay, OpenOverlay, Overlay,
    OverlayAlign, OverlayBehavior, OverlayBounds, OverlayClosed, OverlayEdge, OverlayId,
    OverlayInset, OverlayLayer, OverlayOpen, OverlayPlacement, OverlayPlugin, OverlayPreviousFocus,
    OverlaySet, OverlaySize, OverlayViewport, ResizeOverlay, ViewportAnchor,
};
#[cfg(feature = "store")]
pub use pane_store::{Schema as PaneStore, StorePlugin};
#[cfg(all(host, feature = "settings"))]
pub use settings::LayoutStartupSet;
pub use side_panel::{
    ResizeSidePanel, SetSidePanelMode, SetSidePanelOpen, SidePanel, SidePanelChanged,
    SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelPlugin, SidePanelSet, SidePanelSize,
    ToggleSidePanel,
};
pub use topology::{
    LayoutPlugin, Pane, PaneId, PaneSet, PaneSize, PaneSplit, PaneSplitDirection, SelectRequest,
    SelectionChanged, SpawnSeq,
};
pub use workspace::{
    SelectWorkspaceStack, SelectWorkspaceTab, TogglePaneZoom, WorkspacePlugin, WorkspaceSet,
    WorkspaceStack, WorkspaceStackId, WorkspaceStackSelected, WorkspaceTab, WorkspaceTabId,
    WorkspaceTabSelected, WorkspaceZoomed,
};

#[cfg(all(host, feature = "host"))]
pub use host::{
    AgentOpenBeside, AgentPaneDirection, Browser, BrowserGoBackRequest, BrowserGoForwardRequest,
    BrowserNavigateRequest, CloseRequiresConfirmation, CloseStackReason, CloseStackRequest,
    ContributedCommandChosen, ErrorPage, Header, LauncherDismissRequest, LayoutCef,
    LayoutCefPlugin, LayoutCefStateSet, LayoutContractPlugin, LayoutRestoreCommitted,
    LayoutRestoreRequest, LayoutRuntimePlugin, LayoutStoreSet, LayoutUiStateUpdates, Loading,
    NavigationState, NewTabRequest, Open, OpenBesideRequest, OpenInNewStackRequest,
    PendingWebviewReveal, ReloadRevision, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    TerminalLayoutSpawnRequest, UpdateStage, UpdateState, active, active_pane, apply, archive,
    bookmark, cef, contract, hosted_page, overlay, page_context, page_slot, pane, placement,
    plugin, presentation, profile, projection, side_sheet, snapshot, space, stack, state_source,
    tab, target, toggle, tool, warm_page, window, workspace_snapshot, workspace_snapshot_publish,
    worktree, zen_peek,
};

pub const PANE_GAP_PX: f32 = 4.0;

#[cfg(feature = "geometry")]
mod geometry;
mod hierarchy;
pub mod modal;
#[cfg(feature = "store")]
mod pane_store;
pub mod side_panel;
mod topology;
pub mod workspace;

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(feature = "contracts")]
pub mod event;
#[cfg(feature = "contracts")]
pub mod protocol;
#[cfg(feature = "contracts")]
pub mod state;

#[cfg(all(ui, feature = "host"))]
pub mod ui;

#[cfg(all(host, feature = "settings"))]
pub mod settings;

#[cfg(all(host, feature = "host"))]
mod driver;
#[cfg(all(host, feature = "host"))]
pub mod host;
