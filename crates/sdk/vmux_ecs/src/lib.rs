extern crate self as vmux_ecs;

pub use bevy_ecs;

pub use vmux_macro::component;
pub use vmux_macro::ecs_channels as channels;
pub use vmux_macro::phantom_default;
pub use vmux_macro::plugin;
pub use vmux_macro::relation;
pub use vmux_macro::system_set;
pub use vmux_macro::types;

pub use vmux_channel as channel;
#[cfg(feature = "store")]
pub use vmux_macro::ecs_store as store;
pub use vmux_task::{
    AsyncTask, IoTask, IoTaskList, IoTaskPlugin, IoTaskSet, TaskApply, TaskError, TaskFailure,
    TaskPlugin, TaskResult, TaskResultMut, TaskResultOps, TaskSet, TaskToken, TaskTokenOps,
    TaskWake, TaskWakeOps, TaskWaker, TaskWakerMut, TaskWakerOps,
};
#[cfg(feature = "headless-host")]
pub use vmux_task::{
    TokioRuntime, TokioRuntimeOps, TokioRuntimePlugin, TokioTask, TokioTaskMut, TokioTaskOps,
    TokioTaskOutcome,
};
pub use vmux_time as time;

pub use accordion::{
    AccordionCollapseAllRequest, AccordionExpanded, AccordionGroup, AccordionItem, AccordionMode,
    AccordionPlugin, AccordionSet, AccordionSetExpandedRequest, AccordionToggleRequest,
};
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub use archive::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
pub use checkbox_group::{
    CheckState, CheckboxGroupChecked, CheckboxGroupEntry, CheckboxGroupItem, CheckboxGroupPlugin,
    CheckboxGroupSet, CheckboxGroupToggleAllRequest, CheckboxGroupToggleItemRequest,
};
pub use combobox::{
    ComboboxClearSelectionRequest, ComboboxEntry, ComboboxMode, ComboboxOption, ComboboxPlugin,
    ComboboxSelected, ComboboxSet, ComboboxSetOpenRequest, ComboboxSetQueryRequest,
    ComboboxStepDirection, ComboboxStepHighlightRequest, ComboboxToggleSelectRequest,
};
#[cfg(feature = "contracts")]
pub use component::ProcessAnchor;
pub use component::{
    Active, Bookmark, BookmarkOrder, CheckUpdatesRequest, Collapsed, CollectionView, Cwd,
    Description, EffectiveStartupUrl, EntityTarget, EntityTargetOps, Folder, HostShell,
    JsonArguments, JsonArgumentsOps, KeyboardOwner, PagePresented, Pin, RegistrationOrder,
    Terminal, TransitionType, TuiWindow, Url, Uuid, Visit, VisitCount, VisitedUrl,
    WindowFullscreen, WindowFullscreenSet,
};
#[cfg(feature = "product")]
pub use component::{PendingPrompt, PendingPromptAttachments};
pub use date_picker::{
    CalendarDate, DatePickerClearRequest, DatePickerEntry, DatePickerNavigateMonthRequest,
    DatePickerPlugin, DatePickerSelectDateRequest, DatePickerSet, DatePickerSetOpenRequest,
};
pub use dialog_stack::{
    DialogCloseRequest, DialogDismissAllRequest, DialogEscapeRequest, DialogLayer, DialogLayerOpen,
    DialogOpenRequest, DialogStack, DialogStackPlugin, DialogStackSet,
};
pub use dirty::{Dirty, DirtyPlugin, DirtySet};
pub use external_identity::{
    ExternalIdentity, ExternalIdentityIndex, ExternalIdentityIndexOps, ExternalIdentityIndexPlugin,
    ExternalIdentityIndexSet,
};
#[cfg(all(feature = "ui", feature = "headless-host", feature = "product"))]
pub use file_ui_state::{FileUiStateUpdates, FileUiStateWrite};
pub use form::{
    FormBlurFieldRequest, FormChangeFieldRequest, FormCompleteSubmitRequest, FormFieldDirty,
    FormFieldEntry, FormFieldTouched, FormKey, FormPlugin, FormRegisterFieldRequest,
    FormResetRequest, FormSet, FormSetErrorRequest, FormState, FormStatus, FormSubmitRequest,
    FormSubmitted, FormValidateRequest,
};
pub use generation::{
    AtGeneration, AtGenerationOps, Generation, GenerationMut, GenerationOps, GenerationPlugin,
    GenerationSet, GlobalSequence, GlobalSequenceMut, GlobalSequenceOps, SequenceCounter,
    SequenceCounterMut, SequenceCounterOps, Stale,
};
pub use identity::{
    IdentityIndex, IdentityIndexOps, IdentityIndexPlugin, IdentityIndexSet, IdentityIndexWriter,
    IdentityLookupError,
};
pub use job_wake::{JobWake, JobWakeOps, TaskPoll};
pub use kanban::{
    KanbanCardEntry, KanbanCardOrder, KanbanColumnEntry, KanbanMoveCardRequest, KanbanPlugin,
    KanbanSet,
};
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub use launcher::{
    CommandBarContribution, CommandBarContributionActivated, CommandBarContributionOps,
    CommandBarQueryChanged, ContributedCommandChosen, HostsLauncher, InlineTransitionRequested,
    LauncherDismissRequest, RendersLauncherPanel, RestoreKeyboardToStack, StackInPaneChosen,
    WorkspaceSelectionStateOps,
};
pub use lease::{LeaseGranted, LeaseMode, LeasePlugin, LeaseRequest, LeaseSet};
pub use menu_state::{
    MenuCheckItem, MenuCloseSubmenuRequest, MenuItemChecked, MenuOpenSubmenuRequest,
    MenuRadioOption, MenuSelectRadioRequest, MenuSetOpenRequest, MenuStatePlugin, MenuStateSet,
    MenuToggleCheckRequest, MenuTreeEntry,
};
#[cfg(feature = "contracts")]
pub use notify::{AgentAttention, AgentDoneUnseen, BellReceived, OsNotify, TerminalAlertUnseen};
pub use number_field::{
    NumberFieldBoundsRequest, NumberFieldEntry, NumberFieldPlugin, NumberFieldSet,
    NumberFieldSetRequest, NumberFieldStepRequest,
};
pub use operation::{
    Operation, OperationAdmitted, OperationBundle, OperationCompleted, OperationError,
    OperationErrorOps, OperationKind, OperationKindOps, OperationPlugin, OperationPolicy,
    OperationRetained, OperationRetry, OperationRetryOps, OperationRetryRequested,
    OperationRetryWaiting, OperationSet, OperationState, OperationTarget, OperationTargetRevision,
    OperationTargetRevisionOps, OperationTimeout, TargetedOperations,
};
pub use order::{Order, OrderPlugin, OrderPosition, OrderSet, ReorderRequest, Reordered};
pub use otp::{
    OtpBackspaceRequest, OtpClearRequest, OtpEntry, OtpFocusSlotRequest, OtpInputPlugin,
    OtpInputSet, OtpPasteRequest, OtpTypeCharRequest,
};
#[cfg(all(host, feature = "host", feature = "product"))]
pub use overlay::{FixedWindowOverlay, Overlay, OverlayShownInline, OverlayState, WindowOverlay};
#[cfg(feature = "contracts")]
pub use page_metadata::{PageIdentity, PageMetadata};
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub use page_open::{
    AgentOpenBeside, AgentPaneDirection, CefPageAttachRequest, NewTabRequest, OpenPolicy,
    OpenRequest, PageNavigation, PageNavigationOps, PageOpenDeferred, PageOpenError,
    PageOpenHandled, PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget, PageOpenTask,
    PageTransition,
};
pub use pagination::{
    PaginationEntry, PaginationGoToRequest, PaginationPlugin, PaginationSet,
    PaginationSetTotalRequest, PaginationStepRequest,
};
pub use palette::{
    PaletteCloseRequest, PaletteOpenRequest, PalettePlugin, PaletteQueryRequest, PaletteSet,
    PaletteState, PaletteStepDirection, PaletteStepSelectionRequest,
};
pub use pipeline::{DomainSet, FinalizeSet, IngressSet, PipelinePlugin, PresentSet};
pub use popover::{
    PopoverCloseRequest, PopoverDismissAllRequest, PopoverEntry, PopoverOpen, PopoverOpenRequest,
    PopoverPlacement, PopoverPlugin, PopoverSet, PopoverToggleRequest,
};
pub use primitives::PrimitivesPlugin;
#[cfg(feature = "contracts")]
pub use process_id::ProcessId;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub use process_id::ProcessPresentationRequest;
pub use profile_identity::{ProfileId, ProfileLabel};
pub use radio::{
    RadioChecked, RadioClearRequest, RadioGroup, RadioGroupPlugin, RadioGroupSet, RadioItem,
    RadioOrientation, RadioSelectRequest, RadioStepDirection, RadioStepRequest,
};
pub use rename::{Icon, IconOps, RenamePlugin, RenameRequest, Renamed};
pub use resource_path::{ContentDigest, ContentDigestOps, FilePath, FilePathOps};
pub use revision::{BaseRevision, Revision};
pub use roving::{
    RovingClearRequest, RovingFocusPlugin, RovingFocusRequest, RovingFocusSet, RovingFocused,
    RovingGroup, RovingItem, RovingStep, RovingStepRequest, RovingTypeaheadRequest,
};
pub use schedule::ScheduleExecutorPlugin;
pub use selection::{SelectRequest, Selected, SelectionPlugin, SelectionSet};
pub use shutdown::{
    Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPending, ShutdownPhase, ShutdownPlugin,
    ShutdownRequest, ShutdownSet, ShutdownState, ShutdownStateMut, ShutdownStateOps,
    ShutdownTimeout,
};
pub use slider::{
    SliderEntry, SliderPlugin, SliderSet, SliderSetBoundsRequest, SliderSetRangeEndRequest,
    SliderSetValueRequest, SliderStepRequest,
};
pub use split::{
    SplitPaneKey, SplitPlugin, SplitRatio, SplitResetRequest, SplitResizeRequest, SplitSet,
};
pub use status::{
    Busy, Failure, FailureOps, Loading, Progress, ProgressOps, Ready, Retired, StatusPlugin,
};
#[cfg(feature = "store")]
pub use store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, SchemaPlugin, StorePath,
    StoreWriteRequest, StoreWriteResult,
};
pub use table::{
    TableClearSelectionRequest, TablePlugin, TableRowEntry, TableRowSelected, TableRowStep,
    TableSelectAllRequest, TableSet, TableSetFilterRequest, TableSortDirection, TableStateEntry,
    TableStepActiveRowRequest, TableToggleSelectRowRequest, TableToggleSortRequest,
};
pub use tabs::{
    TabActivateRequest, TabCloseRequest, TabDirty, TabEntry, TabOpenRequest, TabReorderRequest,
    TabsPlugin, TabsSet,
};
pub use timestamp::{
    ActivateRequest, ArchiveRequest, ArchivedAt, CreatedAt, ExpiresAt, ExpiresAtOps,
    LastActivatedAt, LastActivatedAtOps, LastVisitedAt, TimestampPlugin, Touch, UnarchiveRequest,
    UnixMillis, UpdatedAt,
};
pub use toast::{
    ToastDismissAllRequest, ToastDismissRequest, ToastEntry, ToastExpiresAt, ToastPauseRequest,
    ToastPaused, ToastPlugin, ToastPushRequest, ToastResumeRequest, ToastSet, ToastTone,
};
pub use toggle::{Disabled, Toggle, TogglePlugin, Toggled, TogglesPlugin};
pub use toggle_group::{
    ToggleGroupClearRequest, ToggleGroupEntry, ToggleGroupItem, ToggleGroupMode, ToggleGroupPlugin,
    ToggleGroupPressRequest, ToggleGroupPressed, ToggleGroupSet,
};
pub use tree::{
    TreeCollapseAllRequest, TreeExpanded, TreeNodeKey, TreePlugin, TreeSet, TreeSetExpandedRequest,
    TreeToggleExpandRequest,
};
#[cfg(feature = "ui")]
pub use ui::{
    RegisteredUiPermissions, UiEmitEvent, UiEmitEventOps, UiEmitJsonEvent, UiEmitReceipt, UiEvent,
    UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiIpcSet, UiPageActivated, UiPageReady, UiReceiveRaw, UiSurface,
    UiWireFormat,
};
#[cfg(feature = "ui")]
pub use ui_state::{
    UiPlugin, UiState, UiStateEmitSet, UiStateFlushSet, UiStateOps, UiStatePlugin, UiStateWrite,
    UiStateWriteOps, UiStateWriter,
};
pub use update::{UpdateStage, UpdateState};
#[cfg(all(feature = "contracts", feature = "product"))]
pub use workflow::ActiveWorkflowRun;
pub use workspace::WorkspaceKind;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub use workspace::{ComputeFocusSet, LayoutStartupSet, StackCommandSet, TabCommandSet};

mod accordion;
#[cfg(all(host, feature = "host", feature = "product"))]
pub mod address;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod agent;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
mod archive;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod bookmark;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod browser;
mod checkbox_group;
#[cfg(feature = "cli")]
pub mod cli;
mod combobox;
mod component;
mod date_picker;
mod dialog_stack;
mod dirty;
mod driver;
#[cfg(feature = "product")]
pub mod event;
mod external_identity;
#[cfg(all(feature = "ui", feature = "headless-host", feature = "product"))]
mod file_ui_state;
mod form;
mod generation;
#[cfg(all(host, feature = "headless-host"))]
pub mod host_spawn;
mod identity;
mod job_wake;
mod kanban;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod launcher;
mod lease;
mod menu_state;
#[cfg(feature = "contracts")]
pub mod notify;
mod number_field;
mod operation;
mod order;
mod otp;
#[cfg(all(host, feature = "host", feature = "product"))]
pub mod overlay;
#[cfg(all(host, feature = "host", feature = "product"))]
pub mod page;
#[cfg(feature = "ui")]
pub mod page_location;
#[cfg(feature = "contracts")]
pub mod page_metadata;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod page_open;
mod pagination;
mod palette;
pub mod pipeline;
mod popover;
mod primitives;
#[cfg(feature = "contracts")]
pub mod process_id;
#[cfg(all(host, feature = "headless-host"))]
pub mod profile;
mod profile_identity;
mod radio;
#[cfg(feature = "records")]
pub mod record;
mod rename;
mod resource_path;
pub mod revision;
mod roving;
mod schedule;
pub mod scroll;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod search;
mod selection;
#[cfg(all(host, feature = "headless-host"))]
pub mod service;
mod shutdown;
mod slider;
mod split;
mod status;
mod table;
mod tabs;
#[cfg(feature = "store")]
pub mod store {
    pub use crate::workspace_store::{
        PageRestore, StoreAppExt, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest,
        WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore,
        WorkspaceStoreValidator, WorkspaceStoreValidators, WorkspaceStored,
    };
    pub use vmux_store::{
        App, AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, Dirty,
        FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
        FileStoreError, FileStorePlugin, FileStoreSet, Phase, RestoreValidator, Save, Schema,
        SchemaFilter, SchemaPlugin, State, StateMut, StateOps, StoreDomain, StorePath, StoreScope,
        StoreTicket, StoreTicketClock, StoreTicketIssuer, StoreValidator, StoreValidators,
        StoreWriteRequest, StoreWriteResult, TypeRegistry, Types, With, WorldFilter,
    };
}
#[cfg(feature = "product")]
pub mod team;
#[cfg(all(host, feature = "headless-host", feature = "product"))]
pub mod terminal;
mod timestamp;
mod toast;
mod toggle;
mod toggle_group;
mod tree;
pub mod types;
#[cfg(feature = "ui")]
pub mod ui;
#[cfg(feature = "ui")]
mod ui_state;
pub mod update;
#[cfg(feature = "clipboard")]
pub mod clipboard {
    pub use crate::driver::clipboard::Clipboard;
}
#[cfg(all(host, feature = "watch"))]
pub mod watch;
#[cfg(all(host, feature = "watch"))]
mod watch_runtime;
#[cfg(all(feature = "contracts", feature = "product"))]
mod workflow;
pub mod workspace;
#[cfg(feature = "store")]
mod workspace_store;
