#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

pub use external_surface::{
    ActivateExternalSurface, CloseExternalSurface, CloseExternalSurfacePane,
    ConfigureExternalSurface, ExternalAppId, ExternalSurfaceBounds, ExternalSurfaceId,
    ExternalSurfaceKind, ExternalSurfacePane, ExternalSurfacePlugin, ExternalSurfaceSet,
    ExternalSurfaceState, MapExternalSurface, RequestExternalSurfaceFullscreen,
    UnmapExternalSurface, UpdateExternalSurfaceAppId, UpdateExternalSurfaceTitle,
};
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
pub use side_panel::{
    ResizeSidePanel, SetSidePanelMode, SetSidePanelOpen, SidePanel, SidePanelChanged,
    SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelPlugin, SidePanelSet, SidePanelSize,
    ToggleSidePanel,
};
pub use topology::{
    LayoutPlugin, Pane, PaneId, PaneSet, PaneSize, PaneSplit, PaneSplitDirection, SelectRequest,
    SelectionChanged, SpawnSeq,
};
#[cfg(feature = "host")]
pub use vmux_ecs::LayoutStartupSet;
pub use workspace::{
    SelectWorkspaceStack, SelectWorkspaceTab, TogglePaneZoom, WorkspacePlugin, WorkspaceSet,
    WorkspaceStack, WorkspaceStackId, WorkspaceStackSelected, WorkspaceTab, WorkspaceTabId,
    WorkspaceTabSelected, WorkspaceZoomed,
};

#[cfg(feature = "host")]
pub use host::{
    Browser, BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest,
    CloseRequiresConfirmation, CloseStackReason, CloseStackRequest, ContributedCommandChosen,
    ErrorPage, Header, LauncherDismissRequest, LayoutCef, LayoutCefPlugin, LayoutCefStateSet,
    LayoutContractPlugin, LayoutRestoreCommitted, LayoutRestoreRequest, LayoutRuntimePlugin,
    LayoutStoreSet, LayoutUiStateUpdates, Loading, NavigationState, Open, OpenBesideRequest,
    OpenInNewStackRequest, PendingWebviewReveal, ReloadRevision, TabLayoutSpawnContent,
    TabLayoutSpawnRequest, TerminalLayoutSpawnRequest, active, active_pane, apply, archive, cef,
    contract, hosted_page, overlay, page_context, page_slot, pane, placement, plugin, presentation,
    profile, projection, side_sheet, snapshot, space, stack, state_source, tab, target, toggle,
    tool, warm_page, window, workspace_snapshot, workspace_snapshot_publish, worktree, zen_peek,
};

pub const PANE_GAP_PX: f32 = 4.0;

pub mod external_surface;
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
#[vmux_feature::manifest]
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
pub(crate) mod fingerprint;
#[cfg(feature = "host")]
pub mod host;
#[cfg(any(feature = "host", all(ui, feature = "ui")))]
mod platform;
