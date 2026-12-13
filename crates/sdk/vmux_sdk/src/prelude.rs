#[cfg(feature = "window")]
pub use crate::DefaultPlugins;
#[cfg(feature = "ecs")]
pub use crate::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use crate::MobilePlugins;
#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub use crate::ServerPlugins;
pub use bevy_app::{
    App, AppExit, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, PreStartup, PreUpdate,
    Startup, Update,
};

#[cfg(feature = "contracts")]
pub use vmux_api::{
    BinEvent, HostEvent, UiEvent as UiEventContract, UiEventPermissions, UiStateFrame, UiStatePatch,
};
#[cfg(feature = "capture-recording")]
pub use vmux_capture::recording::{
    CaptureRecordingCancelRequest, CaptureRecordingFinishRequest, CaptureRecordingPauseRequest,
    CaptureRecordingResumeRequest, CaptureRecordingStartRequest, CaptureRecordingStartResponse,
    CaptureRecordingStopRequest, CaptureRecordingStopResponse, CapturedRecording, RecordingPlugin,
    RecordingSet, RecordingStatus,
};
#[cfg(feature = "capture-screenshots")]
pub use vmux_capture::screenshots::{
    CaptureScreenshotRequest, CaptureScreenshotResponse, CapturedScreenshot, ScreenshotPlugin,
    ScreenshotSet,
};
#[cfg(any(feature = "capture-screenshots", feature = "capture-recording"))]
pub use vmux_capture::{CaptureSize, CaptureTarget, CropRect};
#[cfg(feature = "ecs")]
pub use vmux_ecs::{
    AccordionCollapseAllRequest, AccordionExpanded, AccordionGroup, AccordionItem, AccordionMode,
    AccordionPlugin, AccordionSet, AccordionSetExpandedRequest, AccordionToggleRequest,
    CalendarDate, CheckState, CheckboxGroupChecked, CheckboxGroupEntry, CheckboxGroupItem,
    CheckboxGroupPlugin, CheckboxGroupSet, CheckboxGroupToggleAllRequest,
    CheckboxGroupToggleItemRequest, ComboboxClearSelectionRequest, ComboboxEntry, ComboboxMode,
    ComboboxOption, ComboboxPlugin, ComboboxSelected, ComboboxSet, ComboboxSetOpenRequest,
    ComboboxSetQueryRequest, ComboboxStepDirection, ComboboxStepHighlightRequest,
    ComboboxToggleSelectRequest, DatePickerClearRequest, DatePickerEntry,
    DatePickerNavigateMonthRequest, DatePickerPlugin, DatePickerSelectDateRequest, DatePickerSet,
    DatePickerSetOpenRequest, DialogCloseRequest, DialogDismissAllRequest, DialogEscapeRequest,
    DialogLayer, DialogLayerOpen, DialogOpenRequest, DialogStack, DialogStackPlugin,
    DialogStackSet, Dirty, DirtyPlugin, FilePath, FormBlurFieldRequest, FormChangeFieldRequest,
    FormCompleteSubmitRequest, FormFieldDirty, FormFieldEntry, FormFieldTouched, FormKey,
    FormPlugin, FormRegisterFieldRequest, FormResetRequest, FormSet, FormSetErrorRequest,
    FormState, FormStatus, FormSubmitRequest, FormSubmitted, FormValidateRequest, Generation,
    GenerationPlugin, IdentityIndex, IdentityIndexPlugin, KanbanCardEntry, KanbanCardOrder,
    KanbanColumnEntry, KanbanMoveCardRequest, KanbanPlugin, KanbanSet, LeasePlugin, MenuCheckItem,
    MenuCloseSubmenuRequest, MenuItemChecked, MenuOpenSubmenuRequest, MenuRadioOption,
    MenuSelectRadioRequest, MenuSetOpenRequest, MenuStatePlugin, MenuStateSet,
    MenuToggleCheckRequest, MenuTreeEntry, NumberFieldBoundsRequest, NumberFieldEntry,
    NumberFieldPlugin, NumberFieldSet, NumberFieldSetRequest, NumberFieldStepRequest, Operation,
    OperationCompleted, OperationPlugin, OperationPolicy, OperationState, OtpBackspaceRequest,
    OtpClearRequest, OtpEntry, OtpFocusSlotRequest, OtpInputPlugin, OtpInputSet, OtpPasteRequest,
    OtpTypeCharRequest, PaginationEntry, PaginationGoToRequest, PaginationPlugin, PaginationSet,
    PaginationSetTotalRequest, PaginationStepRequest, PaletteCloseRequest, PaletteOpenRequest,
    PalettePlugin, PaletteQueryRequest, PaletteSet, PaletteState, PaletteStepDirection,
    PaletteStepSelectionRequest, PopoverCloseRequest, PopoverDismissAllRequest, PopoverEntry,
    PopoverOpen, PopoverOpenRequest, PopoverPlacement, PopoverPlugin, PopoverSet,
    PopoverToggleRequest, RadioChecked, RadioClearRequest, RadioGroup, RadioGroupPlugin,
    RadioGroupSet, RadioItem, RadioOrientation, RadioSelectRequest, RadioStepDirection,
    RadioStepRequest, Revision, RovingClearRequest, RovingFocusPlugin, RovingFocusRequest,
    RovingFocusSet, RovingFocused, RovingGroup, RovingItem, RovingStep, RovingStepRequest,
    RovingTypeaheadRequest, ScheduleExecutorPlugin, SelectRequest, Selected, SelectionPlugin,
    ShutdownPlugin, ShutdownRequest, SliderEntry, SliderPlugin, SliderSet, SliderSetBoundsRequest,
    SliderSetRangeEndRequest, SliderSetValueRequest, SliderStepRequest, SplitPaneKey, SplitPlugin,
    SplitRatio, SplitResetRequest, SplitResizeRequest, SplitSet, TabActivateRequest,
    TabCloseRequest, TabDirty, TabEntry, TabOpenRequest, TabReorderRequest,
    TableClearSelectionRequest, TablePlugin, TableRowEntry, TableRowSelected, TableRowStep,
    TableSelectAllRequest, TableSet, TableSetFilterRequest, TableSortDirection, TableStateEntry,
    TableStepActiveRowRequest, TableToggleSelectRowRequest, TableToggleSortRequest, TabsPlugin,
    TabsSet, ToastDismissAllRequest, ToastDismissRequest, ToastEntry, ToastExpiresAt,
    ToastPauseRequest, ToastPaused, ToastPlugin, ToastPushRequest, ToastResumeRequest, ToastSet,
    ToastTone, ToggleGroupClearRequest, ToggleGroupEntry, ToggleGroupItem, ToggleGroupMode,
    ToggleGroupPlugin, ToggleGroupPressRequest, ToggleGroupPressed, ToggleGroupSet,
    TreeCollapseAllRequest, TreeExpanded, TreeNodeKey, TreePlugin, TreeSet, TreeSetExpandedRequest,
    TreeToggleExpandRequest,
};
#[cfg(any(feature = "ui", feature = "page-host", feature = "ui-bridge"))]
pub use vmux_ecs::{
    RegisteredUiPermissions, UiEmitEvent, UiEvent, UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiPageActivated,
    UiPageReady, UiPlugin, UiReceiveRaw, UiState, UiStateEmitSet, UiStateFlushSet, UiStatePlugin,
    UiStateWrite, UiStateWriter,
};
#[cfg(feature = "flex")]
pub use vmux_flex::{ComputedNode, FlexPlugin, FlexViewport, LayoutContext, Node, PrimaryViewport};
#[cfg(feature = "ui-bridge")]
pub use vmux_http::{
    HttpServer, UiHttpBridge, UiHttpBridgeConfig, UiHttpBridgeOps, UiHttpBridgePlugin, UiHttpOutbox,
};
#[cfg(feature = "web")]
pub use vmux_http::{
    WebDocument, WebPagePlugin, WebPageSet, WebRequest, WebResponder, WebServer, WebServerConfig,
};
#[cfg(all(feature = "jobs", unix))]
pub use vmux_job::process::{BoundedOutput, BoundedProcess, BoundedProcessOptions, ProcessError};
#[cfg(feature = "jobs")]
pub use vmux_job::{
    Job, JobOwner, JobOwnerOps, JobPlugin, JobReady, JobRequest, JobResult, JobSet, JobWake,
    JobsPlugin,
};
#[cfg(feature = "lsp")]
pub use vmux_lsp::LspPlugin;
#[cfg(feature = "menu")]
pub use vmux_macro::sdk_menu as menu;
#[cfg(feature = "page")]
pub use vmux_macro::sdk_page as page;
#[cfg(feature = "store")]
pub use vmux_macro::sdk_store as store;
#[cfg(feature = "ecs")]
pub use vmux_macro::{
    component, phantom_default, relation, sdk_channels as channels, sdk_plugin as plugin,
    system_set,
};
#[cfg(feature = "contracts")]
pub use vmux_macro::{
    sdk_contract as contract, sdk_host_event as host_event, sdk_string_id as string_id,
    sdk_ui_event as ui_event, sdk_ui_state as ui_state, sdk_ui_state_patch as ui_state_patch,
};
#[cfg(feature = "menu-native")]
pub use vmux_menu::NativeMenuPlugin;
#[cfg(feature = "menu")]
pub use vmux_menu::{
    Entry as MenuEntry, MenuAction, MenuActionPlugin, MenuBar, MenuPlugin, MenuSet,
    Selected as MenuActionSelected, Selection as MenuSelection, Submenu,
};
#[cfg(feature = "page-host")]
pub use vmux_page::{
    HostedPage, PageAppearance, PageBounds, PageFocusRequest, PageHostMode, PageHostPlugin,
    PageHostSet, PageLifecycle, PageRoot, PageScriptRequest, PageStylesheet,
};
#[cfg(feature = "page")]
pub use vmux_page::{Page, PagePlacement, PagePlugin, PageRegistration, StaticPage};
#[cfg(feature = "query")]
pub use vmux_query::{
    FetchNextPage, FetchPreviousPage, InfiniteFetchRequest, InfinitePageDirection,
    InfinitePageOutput, InfinitePages, InfiniteQueryClient, InfiniteQueryFetch, InfiniteQueryKey,
    InfiniteQueryPlugin, InfiniteQuerySubscription, MutationClient, MutationCompleted,
    MutationFailed, MutationPhase, MutationPlugin, MutationRecord, MutationRequest, MutationRun,
    QueryCacheCancel, QueryCacheClient, QueryCacheFetch, QueryCacheInvalidate, QueryCacheMeta,
    QueryCachePlugin, QueryCacheSubscription, QueryCancelRequest, QueryClient, QueryFetch,
    QueryFetchPending, QueryFetchRequest, QueryInvalidate, QueryInvalidateTag, QueryKey,
    QueryPhase, QueryPlugin, QueryPolicy, QueryRuntimePlugin, QuerySet, QuerySnapshot,
    QuerySubscription, QueryTags,
};
#[cfg(feature = "runner")]
pub use vmux_runner::{HeadlessRunnerPlugin, TokioRuntime, TokioRuntimePlugin};
#[cfg(feature = "store")]
pub use vmux_store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, SchemaPlugin, StorePath, StoreWriteRequest,
    StoreWriteResult,
};
#[cfg(feature = "test-harness")]
pub use vmux_test::{
    RecordedUiState, RecordedUiStateView, TestApp, TestAppExt, TestPagePlugin,
    UiStateRecorderPlugin,
};
#[cfg(feature = "ui")]
pub use vmux_ui::hooks::{UiEventExt, send as send_ui_event, use_ui_state};
#[cfg(feature = "nav")]
pub use vmux_ui::nav::{
    DeclareTab, DismissModal, GoBack, NavDepth, NavTab, NavigationPlugin, NavigationSet,
    NavigationSnapshot, PopToRoot, PresentRoute, Presentation, PresentedModal, PushRoute, Route,
    SelectTab, SelectedTab, Shows,
};
#[cfg(all(feature = "window-native", not(target_os = "ios")))]
pub use vmux_window::ReactiveWakePlugin;
#[cfg(feature = "tray")]
pub use vmux_window::tray::{
    TrayConfig, TrayIconData, TrayIconUpdate, TrayItem, TrayItemSelected, TrayItemUpdate,
    TrayPlugin, TraySet,
};
#[cfg(feature = "update")]
pub use vmux_window::update::{
    CheckUpdatesRequest, UpdateConfig, UpdatePhase, UpdatePlugin, UpdatePolicy, UpdateSet,
    UpdateStatus,
};
#[cfg(feature = "window")]
pub use vmux_window::{
    CloseWindowRequest, DisplayRelocationPlugin, HideAllWindowsRequest, HostWindow,
    OpenWindowRequest, ReactiveWakePolicy, ShowAllWindowsRequest, WindowHostConfig,
    WindowHostPlugin,
};
#[cfg(feature = "window-diagnostics")]
pub use vmux_window::{DiagnosticsConfig, DiagnosticsPlugin};
#[cfg(feature = "mobile")]
pub use vmux_window::{MobileHostConfig, MobileHostPlugin, MobileRuntime};
