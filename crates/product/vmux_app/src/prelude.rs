#[cfg(feature = "cli")]
pub use crate::CliAppPlugins;
#[cfg(feature = "daemon")]
pub use crate::DaemonAppPlugins;
#[cfg(feature = "desktop")]
pub use crate::DesktopAppPlugins;
#[cfg(feature = "mobile")]
pub use crate::MobileAppPlugins;
pub use bevy_app::{
    App, AppExit, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, PreStartup, PreUpdate,
    Startup, Update,
};

#[cfg(feature = "ecs")]
pub use crate::VmuxEcsPlugin;
#[cfg(feature = "git")]
pub use crate::git_page::GitPlugin;
#[cfg(feature = "acp")]
pub use vmux_agent::AcpPlugin;
#[cfg(feature = "contracts")]
pub use vmux_api::{
    BinEvent, HostEvent, UiEvent as UiEventContract, UiEventPermissions, UiStateFrame, UiStatePatch,
};
#[cfg(feature = "browser")]
pub use vmux_browser::BrowserPlugin;
#[cfg(feature = "runner")]
pub use vmux_ecs::{AsyncRuntime, AsyncRuntimePlugin, RunnerPlugin};
#[cfg(feature = "ecs")]
pub use vmux_ecs::{
    Busy, ClearSelection, ClearTextDraftRequest, CollectionSelectionPlugin, ContextMenuAnchor,
    Dirty, DirtyPlugin, DismissContextMenuRequest, Failure, FilePath, FilterQuery, Generation,
    GenerationPlugin, IdentityIndex, IdentityIndexPlugin, InteractionPlugin, LeasePlugin, Loading,
    OpenContextMenuRequest, Operation, OperationCompleted, OperationPlugin, OperationPolicy,
    OperationState, Progress, PruneSelection, Ready, Retired, Revision, SelectAll, SelectRange,
    SelectRequest, SelectSingle, Selected, Selection, SelectionChanged, SelectionMode,
    SelectionPlugin, SetFilterQueryRequest, SetTextDraftRequest, ShutdownPlugin, ShutdownRequest,
    StatusPlugin, TextDraft, ToggleSelection,
};
#[cfg(any(feature = "ui", feature = "page-host"))]
pub use vmux_ecs::{
    RegisteredUiPermissions, UiEmitEvent, UiEvent, UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiPageActivated,
    UiPageReady, UiPlugin, UiReceiveRaw, UiState, UiStateEmitSet, UiStateFlushSet, UiStatePlugin,
    UiStateWrite, UiStateWriter,
};
#[cfg(feature = "editor")]
pub use vmux_editor::EditorPlugin;
#[cfg(feature = "explorer")]
pub use vmux_explorer::ExplorerPlugin;
#[cfg(feature = "extension-core")]
pub use vmux_extension::ExtensionPlugin;
#[cfg(feature = "flex")]
pub use vmux_flex::{ComputedNode, FlexPlugin, LayoutContext, Node, PrimaryViewport, Viewport};
#[cfg(feature = "jobs")]
pub use vmux_job::{
    CancelToken, CancelWorkerGroup, CancellationGroup, Capture, JobSet, JobWake, JobsPlugin, Lane,
    WorkerRuntime, WorkerTaskAttempt, WorkerTaskError, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};
#[cfg(feature = "layout")]
pub use vmux_layout::{
    CloseOverlay, DismissOutsideOverlay, DismissTopOverlay, Hierarchy as PaneHierarchy,
    LayoutPlugin, MoveOverlay, OpenOverlay, Overlay, OverlayAlign, OverlayBehavior, OverlayBounds,
    OverlayClosed, OverlayEdge, OverlayId, OverlayInset, OverlayLayer, OverlayOpen,
    OverlayPlacement, OverlayPlugin, OverlayPreviousFocus, OverlaySet, OverlaySize,
    OverlayViewport, Pane, PaneId, PaneSet, PaneSize, PaneSplit, PaneSplitDirection, ResizeOverlay,
    ResizeSidePanel, SelectRequest as PaneSelectRequest, SelectWorkspaceStack, SelectWorkspaceTab,
    SelectionChanged as PaneSelectionChanged, SetSidePanelMode, SetSidePanelOpen, SidePanel,
    SidePanelChanged, SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelPlugin, SidePanelSet,
    SidePanelSize, TogglePaneZoom, ToggleSidePanel, ViewportAnchor, WorkspacePlugin, WorkspaceSet,
    WorkspaceStack, WorkspaceStackId, WorkspaceStackSelected, WorkspaceTab, WorkspaceTabId,
    WorkspaceTabSelected, WorkspaceZoomed,
};
#[cfg(feature = "lsp")]
pub use vmux_lsp::LspPlugin;
#[cfg(feature = "contracts")]
pub use vmux_macro::{command, contract, host_event, ui_event, ui_state, ui_state_patch};
#[cfg(feature = "page-host")]
pub use vmux_page::{
    Appearance as PageAppearance, Bounds as PageBounds, FocusRequest as PageFocusRequest,
    HostConfig as PageHostConfig, HostMode as PageHostMode, HostedPage, HostedPagePlugin,
    Lifecycle as PageLifecycle, PageHostSet, Root as PageRoot, ScriptRequest as PageScriptRequest,
    Stylesheet as PageStylesheet,
};
#[cfg(feature = "page")]
pub use vmux_page::{
    Page, PagePlugin, Placement as PagePlacement, Registration as PageRegistration, page,
};
#[cfg(feature = "project")]
pub use vmux_project::ProjectPlugin;
#[cfg(feature = "service")]
pub use vmux_service::ServicePlugin;
#[cfg(feature = "store")]
pub use vmux_store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, DocumentPlugin, FilePath as StorePath, SchemaPlugin,
    StorePlugin, WriteOutcome, WriteRequest,
};
#[cfg(feature = "terminal")]
pub use vmux_terminal::TerminalPlugin;
#[cfg(feature = "ui")]
pub use vmux_ui::hooks::{send as send_ui_event, use_ui_state};
#[cfg(feature = "menu-native")]
pub use vmux_window::menu::NativeMenuPlugin;
#[cfg(feature = "menu")]
pub use vmux_window::menu::{
    Entry as MenuEntry, MenuActionPlugin, MenuBar, MenuPlugin, MenuSet,
    Selected as MenuActionSelected, Selection as MenuSelection, Submenu,
};
#[cfg(feature = "window")]
pub use vmux_window::{
    Appearance as WindowAppearance, CloseWindowRequest, HideAllWindowsRequest,
    HostConfig as WindowHostConfig, HostWindow, OpenWindowRequest, ReactiveWakePolicy,
    ShowAllWindowsRequest, WindowPlugin,
};
