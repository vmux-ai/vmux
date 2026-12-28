#[cfg(feature = "ecs")]
pub use crate::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use crate::MobilePlugins;
#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub use crate::ServerPlugins;
#[cfg(feature = "window")]
pub use crate::{DefaultPlugins, DesktopConfig, DesktopPlugin, WindowPlugins};
pub use bevy_app::{
    App, AppExit, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, PreStartup, PreUpdate,
    Startup, Update,
};

#[cfg(feature = "jobs")]
pub use crate::platform::*;
#[cfg(any(feature = "web", feature = "ui-bridge"))]
pub use crate::{WebPlugin, WebRequest, WebResponder};
#[cfg(feature = "contracts")]
pub use vmux_api::{
    BinEvent, HostEvent, UiEvent as UiEventContract, UiEventPermissions, UiStateFrame, UiStatePatch,
};
#[cfg(feature = "capture-recording")]
pub use vmux_capture::recording::{
    CapturedRecording, RecordingPlugin, RecordingSet, RecordingStatus,
};
#[cfg(feature = "capture-screenshots")]
pub use vmux_capture::screenshots::{
    CaptureScreenshotRequest, CaptureScreenshotResponse, CapturedScreenshot, ScreenshotPlugin,
    ScreenshotSet,
};
#[cfg(any(feature = "capture-screenshots", feature = "capture-recording"))]
pub use vmux_capture::{CaptureSize, CaptureTarget, CropRect};
#[cfg(feature = "db")]
pub use vmux_db::{
    DbError, DbExecuteCompleted, DbExecuteRequest, DbFailed, DbFtsHit, DbFtsSearchCompleted,
    DbFtsSearchRequest, DbLocation, DbMigrateRequest, DbMigration, DbMigrationCompleted,
    DbOperation, DbOperationKind, DbOutcome, DbParam, DbPlugin, DbQueryCompleted, DbQueryRequest,
    DbRow, DbSet, DbState, DbValue,
};
#[cfg(feature = "typegen")]
pub use vmux_dx::typegen::{
    CaseConvention, ContractSchema, ContractType, EnumTagging, FieldDef, SourceBatch, SourceUnit,
    StructShape, TsType, TypeBody, TypeScriptModule, TypegenError, UiEventEntry, UiStateEntry,
};
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::entity_disabling::Disabled;
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::error::Result as EcsResult;
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::prelude::{
    Add, Added, Allow, AnyOf, BevyError, Bundle, Changed, ChildOf, Children, Command, Commands,
    Component, ContextExt, ContiguousMut, ContiguousRef, Despawn, Discard, Entity, EntityCommands,
    EntityEvent, EntityRef, EntityWorldMut, Event, EventPattern, FromTemplate, Has, If, Insert,
    IntoScheduleConfigs, Local, Message, MessageMutator, MessageReader, MessageWriter, Mut, Name,
    NameOrEntity, NonSend, NonSendMut, ObserverSystemExt, On, Or, ParamSet, Populated,
    PopulatedMessageReader, Query, Ref, Remove, RemovedComponents, Res, ResMut, Resource,
    ResultSeverityExt, Severity, Single, Spawn, SpawnIter, SpawnRelated, SpawnWith, SystemSet,
    Template, With, WithOneRelated, WithRelated, Without, World, children, related, template,
};
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::query::{QueryData, QueryFilter};
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::schedule::{ScheduleLabel, common_conditions};
#[cfg(feature = "ecs")]
pub use vmux_ecs::bevy_ecs::system::SystemParam;
#[cfg(feature = "ecs")]
pub use vmux_ecs::{
    Busy, ClearSelection, ClearTextDraftRequest, CollectionSelectionPlugin, ContextMenuAnchor,
    Dirty, DirtyPlugin, DismissContextMenuRequest, ErrorHandlerPlugin, Failure, FilePath,
    FilterQuery, FrameSchedulePlugin, FrameSet, Generation, GenerationPlugin, IdentityIndex,
    IdentityIndexPlugin, InteractionPlugin, LeasePlugin, Loading, OpenContextMenuRequest,
    Operation, OperationBundle, OperationCompleted, OperationPlugin, OperationPolicy,
    OperationState, Progress, PruneSelection, Ready, Retired, Revision, SelectAll, SelectRange,
    SelectRequest, SelectSingle, Selected, Selection, SelectionChanged, SelectionMode,
    SelectionPlugin, SetFilterQueryRequest, SetTextDraftRequest, ShutdownPlugin, ShutdownRequest,
    StatusPlugin, TextDraft, ToggleSelection,
};
#[cfg(any(feature = "ui", feature = "page-host", feature = "ui-bridge"))]
pub use vmux_ecs::{
    UiEmitEvent, UiEvent, UiIpcReady, UiPageActivated, UiPageReady, UiPlugin, UiState,
    UiStateEmitSet, UiStateFlushSet, UiStateWrite, UiStateWriter,
};
#[cfg(feature = "flag")]
pub use vmux_flag::{
    ApplyFlagSnapshotRequest, AttributeCondition, ClearLocalFlagOverrideRequest, CloudFlagRule,
    FlagChanged, FlagCloudSnapshot, FlagContext, FlagDefinition, FlagEnvOverrides, FlagExposure,
    FlagIndex, FlagKey, FlagKind, FlagLocalOverrides, FlagParseError, FlagPlugin, FlagSet,
    FlagSource, FlagState, FlagValue, Flags, MatchOperator, RecordFlagExposureRequest,
    RegisterFlagRequest, RolloutRule, SetLocalFlagOverrideRequest, TargetingRule,
};
#[cfg(feature = "flex")]
pub use vmux_flex::{ComputedNode, FlexPlugin, FlexViewport, LayoutContext, Node, PrimaryViewport};
#[cfg(feature = "ui-bridge")]
pub use vmux_http::WebSession;
#[cfg(feature = "inspect")]
pub use vmux_inspect::{
    ExportInspectJsonRequest, InspectEntitySummary, InspectEventRecord, InspectOverlayPlugin,
    InspectOverlaySet, InspectOverlayState, InspectProbePlugin, InspectProbeSet,
    InspectProbeUpdateSet, InspectResourceSummary, InspectSnapshot, InspectSnapshotUpdated,
    InspectTab, InspectWatchers, RecordInspectEventRequest, RefreshInspectSnapshotRequest,
    SelectInspectEntityRequest, SetInspectFilterRequest, SetInspectTabRequest,
    ToggleInspectOverlayRequest, TraceTapPlugin,
};
#[cfg(feature = "lsp")]
pub use vmux_lsp::LspPlugin;
#[cfg(feature = "menu")]
pub use vmux_macro::menu;
#[cfg(feature = "page")]
pub use vmux_macro::page;
#[cfg(feature = "store")]
pub use vmux_macro::store;
#[cfg(feature = "ecs")]
pub use vmux_macro::{channels, component, phantom_default, plugin, system_set};
#[cfg(feature = "contracts")]
pub use vmux_macro::{contract, host_event, string_id, ui_event, ui_state, ui_state_patch};
#[cfg(any(
    feature = "os",
    feature = "acl",
    feature = "artifact",
    feature = "autostart",
    feature = "crash",
    feature = "notify",
    feature = "power",
    feature = "shell",
    feature = "update"
))]
pub use vmux_os::OsPlugin;
#[cfg(feature = "acl")]
pub use vmux_os::acl::{
    AclAuditEvent, AclDecision, AclEvaluated, AclPlugin, AclSet, CapabilityGrant, CapabilityId,
    CheckFsReadAccess, CheckFsWriteAccess, CheckIpcAccess, CheckNetworkAccess,
    CheckShellOpenAccess, CheckShellRevealAccess, CheckShellTrashAccess, DenialReason, FsScope,
    IpcScope, NetworkScope, OriginPattern, RegisterCapabilityRequest, RevokeCapabilityRequest,
    ShellScope, SubjectContext, WindowPattern,
};
#[cfg(feature = "autostart")]
pub use vmux_os::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartPlugin,
    AutostartSet, AutostartState, AutostartStatus, CodecError, DesktopEntry, DesktopFileName,
    DisableAutostartRequest, EnableAutostartRequest, LaunchAgentFileName, LaunchAgentPlist,
    QueryAutostartRequest, SecondInstanceArgsReceived, WindowsRunEntry,
};
#[cfg(feature = "crash")]
pub use vmux_os::crash::{
    BreadcrumbRing, CrashBreadcrumb, CrashConfig, CrashConsent, CrashPlugin, CrashReport,
    CrashReportFormat, CrashReportPersisted, CrashReportSummary, CrashReportsDiscovered, CrashSet,
    CrashUploadRequested, DEFAULT_MAX_BREADCRUMBS, DEFAULT_MAX_RETAINED_REPORTS,
    EncodedCrashReport, HomeScrubInput, PendingCrashReports, PurgeCrashReportsRequest,
    RecordBreadcrumbRequest, ScanCrashReportsRequest, ScrubbedCrashReport, ScrubbedText,
    WriteCrashReportRequest,
};
#[cfg(feature = "notify")]
pub use vmux_os::notify::{
    ActiveNotification, DismissNotificationRequest, NotificationBackend, NotificationClicked,
    NotificationDelivered, NotificationDismissed, NotificationDryRunLog, NotificationFailed,
    NotificationId, NotificationPermission, NotificationPermissionState, NotificationUrgency,
    NotifyPlugin, NotifySet, ShowNotificationRequest,
};
#[cfg(feature = "power")]
pub use vmux_os::power::{
    MockPowerBackend, PowerPlugin, PowerSet, PowerSource, PowerState, PowerStateUpdated,
    RefreshPowerStateRequest, ScreenLocked, ScreenUnlocked, SleepAssertionGuard, SleepBlockKind,
    SleepBlocker, SystemDidWake, SystemWillSleep,
};
#[cfg(feature = "shell")]
pub use vmux_os::shell::{
    AllowedUrlSchemes, DeepLinkError, DeepLinkIngress, DeepLinkReceived, DeepLinkRejected,
    DeepLinkSchemes, OpenExternalUrlRequest, RevealPathRequest, ShellBackend, ShellDryRunEntry,
    ShellDryRunLog, ShellError, ShellOperationCompleted, ShellOperationId, ShellOperationKind,
    ShellOutcome, ShellPlugin, ShellSet, TrashPathRequest,
};
#[cfg(feature = "update")]
pub use vmux_os::update::{
    AvailableUpdate, CheckUpdateRequest, UpdateArtifact, UpdateArtifactVerified, UpdateAvailable,
    UpdateChannel, UpdateCheckFailed, UpdateConfig, UpdateManifest, UpdateManifestReceived,
    UpdatePhase, UpdatePlugin, UpdateSet, UpdateState, UpdateTarget, UpdateUpToDate,
    UpdateVerificationFailed, VerifyStagedArtifactRequest,
};
#[cfg(feature = "bridge")]
pub use vmux_page::bridge::{
    BRIDGE_PROTOCOL_VERSION, BarcodeFormat, BarcodeScanCompleted, BarcodeScanRequest,
    BiometricAuthCompleted, BiometricAvailability, BiometricAvailabilityUpdated, BiometricKind,
    BridgeBackend, BridgeHostCommand, BridgeHostEnvelope, BridgeNativeEnvelope, BridgeNativeEvent,
    BridgeNativeJson, BridgeOperation, BridgeOperationKind, BridgeOperationPhase,
    BridgeOutboundChannel, BridgePlugin, BridgeRecorder, BridgeScript, BridgeSet, BridgeWireError,
    BridgeWireErrorOccurred, HapticStyle, PushMessageReceived, PushRegistrationState,
    PushTokenReceived, RegisterPushRequest, RequestBiometricAuthRequest, SafeAreaInsets,
    SafeAreaInsetsUpdated, ShareContentCompleted, ShareContentRequest, TriggerHapticRequest,
};
#[cfg(feature = "webview")]
pub use vmux_page::webview::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded, PageEvalCompleted,
    PageEvalDispatch, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch, PublishedWindowDragRegions,
    WebviewAutomationPlugin, WebviewPlugin, WindowDragRegion, WindowedFrameRect,
    WindowedPageFrames,
};
#[cfg(feature = "page-host")]
pub use vmux_page::{
    HostedPage, PageAppearance, PageBounds, PageFocusRequest, PageHostConfig, PageHostMode,
    PageHostSet, PageLifecycle, PageRoot, PageScriptRequest, PageStylesheet,
};
#[cfg(feature = "mobile")]
pub use vmux_page::{MobileConfig, MobilePlugin, MobileRuntime};
#[cfg(feature = "page")]
pub use vmux_page::{Page, PagePlacement, PagePlugin, PageRegistration};
#[cfg(feature = "query")]
pub use vmux_query::{
    FetchNextPage, FetchPreviousPage, InfiniteCancelRequest, InfiniteFetchRequest,
    InfinitePageDirection, InfinitePageOutput, InfinitePages, InfiniteQueryClient,
    InfiniteQueryKey, InfiniteQueryPlugin, InfiniteQuerySubscription, InfiniteRetryAt,
    MutationCompleted, MutationFailed, MutationPhase, MutationPlugin, MutationRecord,
    MutationRequest, PagedListSnapshot, QueryCancelRequest, QueryClient, QueryFetchRequest,
    QueryInvalidate, QueryInvalidateTag, QueryKey, QueryPhase, QueryPlugin, QueryPolicy, QuerySet,
    QuerySnapshot, QuerySubscription, QueryTags, RetryInfinitePage,
};
#[cfg(feature = "runner")]
pub use vmux_runner::{HeadlessRunnerPlugin, TokioRuntime};
#[cfg(feature = "secret")]
pub use vmux_secret::{
    Backend as SecretBackend, BackendKind as SecretBackendKind, DefaultStore as DefaultSecretStore,
    DeleteRequest as DeleteSecretRequest, Deleted as SecretDeleted, Failed as SecretFailed,
    GetRequest as GetSecretRequest, Key as SecretKey, Loaded as SecretLoaded,
    MemoryEntries as MemorySecrets, Operation as SecretOperation,
    OperationKind as SecretOperationKind, Outcome as SecretOutcome,
    OutcomeKind as SecretOutcomeKind, SecretError, SecretPlugin, SecretSet,
    SetRequest as SetSecretRequest, Stored as SecretStored, Value as SecretValue,
};
#[cfg(feature = "store")]
pub use vmux_store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, DocumentFlushRequest, DocumentFormat, DocumentLoaded,
    DocumentPlugin, DocumentReloadRequest, DocumentSaved, DocumentStoreConfig, DocumentStorePhase,
    DocumentStoreState, SchemaPlugin, StorePath, StorePlugin, StoreWriteRequest, StoreWriteResult,
};
#[cfg(feature = "test-harness")]
pub use vmux_test::{
    RecordedUiState, TestApp, TestDriver, TestPageHandle, TestPagePlugin, UiStateRecorderPlugin,
};
#[cfg(feature = "ui")]
pub use vmux_ui::hooks::{
    DeferredSend, EventListenerError, UiStateBinding, send as send_ui_event,
    use_keyed_versioned_effect, use_selector, use_theme, use_ui_state, use_versioned_effect,
};
#[cfg(feature = "nav")]
pub use vmux_ui::nav::{
    DeclareTab, DismissModal, GoBack, NavDepth, NavTab, NavigationPlugin, NavigationSet,
    NavigationSnapshot, PopToRoot, PresentRoute, Presentation, PresentedModal, PushRoute,
    SelectTab, Shows,
};
#[cfg(all(feature = "window-native", not(target_os = "ios")))]
pub use vmux_window::ReactiveWakePlugin;
#[cfg(feature = "dialog")]
pub use vmux_window::dialog::{
    AlertDialogCompleted, AlertDialogOutcome, AlertDialogRequest, AlertKind, CancelDialogRequest,
    DialogBackend, DialogError, DialogId, DialogKind, DialogOperation, DialogPhase, DialogPlugin,
    DialogSet, DialogTestBackend, FileDialogCompleted, FileDialogOutcome, FileFilter,
    OpenFileDialogRequest, SaveFileDialogRequest,
};
#[cfg(feature = "display")]
pub use vmux_window::display::{
    DisplayBackend, DisplayBounds, DisplayChanged, DisplayConnected, DisplayDisconnected,
    DisplayId, DisplayInfo, DisplayName, DisplayPlugin, DisplayPointHit, DisplayQuery,
    DisplayRefreshRate, DisplayScaleFactor, DisplaySet, DisplaySnapshot, DisplayWorkArea,
    PrimaryDisplay, RefreshDisplaysRequest, SortedDisplays,
};
#[cfg(feature = "hotkey")]
pub use vmux_window::hotkey::{
    HotkeyBackend, HotkeyChord, HotkeyChordParseError, HotkeyHandleGuard, HotkeyId, HotkeyKey,
    HotkeyModifiers, HotkeyPlugin, HotkeyRegistration, HotkeyRegistrationFailed, HotkeySet,
    HotkeyTriggered, InjectHotkeyPress, RegisterHotkeyRequest, UnregisterHotkeyRequest,
};
#[cfg(feature = "menu-native")]
pub use vmux_window::menu::NativeMenuPlugin;
#[cfg(feature = "menu")]
pub use vmux_window::menu::{
    Entry as MenuEntry, MenuActionPlugin, MenuBar, MenuPlugin, MenuSet,
    Selected as MenuActionSelected, Selection as MenuSelection, Submenu,
};
#[cfg(feature = "tray")]
pub use vmux_window::tray::{
    CreateTrayRequest, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest, TrayBackend,
    TrayHandleGuard, TrayIcon, TrayIconClicked, TrayId, TrayMenuItemClicked, TrayMenuItemId,
    TrayMenuItemKind, TrayPlugin, TrayRecordedAction, TrayRecordedActions, TraySet,
    UpdateTrayRequest,
};
#[cfg(feature = "window")]
pub use vmux_window::{
    CloseWindowRequest, FileDragCancelled, FileDragDropped, FileDragHovered, FileDragOutCompleted,
    FileDragOutDispatched, FileDropPosition, HideAllWindowsRequest, HostWindow,
    LoadWindowStatesRequest, OpenWindowRequest, PendingFileDragOut, PersistedWindowGeometry,
    ReactiveWakePolicy, RecordWindowGeometryRequest, SaveWindowStatesRequest,
    ShowAllWindowsRequest, StartFileDragOutRequest, WindowAppearance, WindowFileDropPlugin,
    WindowFileDropSet, WindowFileHoverState, WindowGeometryClamp, WindowGeometryError,
    WindowHostConfig, WindowHostPlugin, WindowPersistenceKey, WindowStateIoFailed,
    WindowStatePlugin, WindowStateSet, WindowStateStore, WindowStatesLoaded, WindowStatesSaved,
};
#[cfg(feature = "window-diagnostics")]
pub use vmux_window::{DiagnosticsConfig, DiagnosticsPlugin};

#[cfg(feature = "ecs")]
pub trait EcsData: Send + Sync + 'static {}

#[cfg(feature = "ecs")]
impl<T: Send + Sync + 'static> EcsData for T {}

#[cfg(feature = "ecs")]
pub trait EcsValue: EcsData + Clone {}

#[cfg(feature = "ecs")]
impl<T: EcsData + Clone> EcsValue for T {}

#[cfg(feature = "ecs")]
pub trait EcsKey: EcsValue + Eq + std::hash::Hash {}

#[cfg(feature = "ecs")]
impl<T: EcsValue + Eq + std::hash::Hash> EcsKey for T {}

#[cfg(feature = "ecs")]
pub trait EcsComponent: Component + EcsValue + Default {}

#[cfg(feature = "ecs")]
impl<T: Component + EcsValue + Default> EcsComponent for T {}

#[cfg(feature = "ecs")]
pub trait EcsResource: Resource + EcsValue + Default {}

#[cfg(feature = "ecs")]
impl<T: Resource + EcsValue + Default> EcsResource for T {}
