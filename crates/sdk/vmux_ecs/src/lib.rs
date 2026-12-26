extern crate self as vmux_ecs;

pub use bevy_ecs;

pub use vmux_macro::channels;
pub use vmux_macro::component;
pub use vmux_macro::phantom_default;
pub use vmux_macro::plugin;
pub use vmux_macro::system_set;
pub use vmux_macro::types;

pub use vmux_channel as channel;
#[cfg(feature = "store")]
pub use vmux_macro::store;
pub use vmux_task::{
    AsyncTask, IoTask, IoTaskPlugin, IoTaskSet, TaskApply, TaskError, TaskFailure, TaskOutcome,
    TaskPlugin, TaskSet, TaskState, TaskToken, TaskWake, TaskWaker,
};
#[cfg(feature = "headless-host")]
pub use vmux_task::{
    TokioRuntime, TokioRuntimePlugin, TokioTask, TokioTaskHandle, TokioTaskOutcome,
};
pub use vmux_time as time;

#[cfg(feature = "contracts")]
pub use appearance::AppearanceState;
pub use appearance::{ColorScheme, ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme};
#[cfg(all(host, feature = "headless-host"))]
pub use archive::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
pub use bevy_ecs::error::{
    BevyError, ContextExt, ErrorContext, ErrorHandler, FallbackErrorHandler, Result as EcsResult,
    ResultSeverityExt, Severity,
};
pub use cascade_remove::CascadeRemovePlugin;
pub use component::{
    Active, Bookmark, BookmarkOrder, CheckUpdatesRequest, Collapsed, CollectionView, Cwd,
    Description, EffectiveStartupUrl, EntityTarget, EntityTargetOps, Folder, GlobalStartupDir,
    GlobalStartupUrl, HandlesPaneFontZoom, HandlesPaneRestart, HostShell, JsonArguments,
    KeyboardOwner, PagePresented, PaneFontZoomChange, PaneFontZoomRequest, PaneRestartRequest,
    PendingPrompt, Pin, RegistrationOrder, Terminal, TransitionType, TuiWindow, Url, Uuid, Visit,
    VisitCount, VisitedUrl, WindowFullscreen, WindowFullscreenSet,
};
#[cfg(feature = "contracts")]
pub use component::{PendingPromptAttachments, ProcessAnchor, ProcessAnchorError};
pub use despawn_children::DespawnChildrenOnRemovePlugin;
pub use dirty::{Dirty, DirtyPlugin, DirtySet};
pub use drag_drop::{
    ActiveDrag, CancelDrag, CompleteDrop, DragCancelled, DragDropPlugin, DragDropSet, DragItem,
    DragKind, DragPayload, DragSession, DragStarted, DragTarget, DropCompleted, StartDrag,
    UpdateDragTarget,
};
pub use error_handler::ErrorHandlerPlugin;
pub use external_identity::{
    ExternalIdentity, ExternalIdentityIndex, ExternalIdentityIndexPlugin, ExternalIdentityIndexSet,
};
pub use feedback::{
    ConfirmPromptOpened, ConfirmPromptPlugin, ConfirmPromptResolved, ConfirmPromptSet,
    ConfirmPromptState, ConfirmRequest, DismissAllToasts, DismissToast, FeedbackPlugin,
    OpenConfirmPrompt, PushToast, ResolveConfirmPrompt, ToastActionTriggered, ToastConfig,
    ToastEntry, ToastPlugin, ToastQueue, ToastSet, ToastSeverity, TriggerToastAction,
    UndoToastBridgePlugin, UndoToastBridgeSet,
};
#[cfg(all(feature = "ui", feature = "headless-host"))]
pub use file_ui_state::{FileUiStateUpdates, FileUiStateWrite};
pub use frame::{FrameSchedulePlugin, FrameSet};
pub use generation::{
    AtGeneration, AtGenerationOps, Generation, GenerationOps, GenerationPlugin, GenerationSet,
    GlobalSequence, SequenceCounter, Stale,
};
pub use identity::{
    IdentityIndex, IdentityIndexPlugin, IdentityIndexSet, IdentityLookupError, IdentityMap,
};
pub use interaction::{
    ClearTextDraftRequest, ContextMenuAnchor, DismissContextMenuRequest, FilterQuery,
    InteractionPlugin, OpenContextMenuRequest, SetFilterQueryRequest, SetTextDraftRequest,
    TextDraft,
};
pub use job_wake::{JobWake, TaskPoll, WakeOnAddPlugin};
#[cfg(all(host, feature = "headless-host"))]
pub use launcher::{
    CommandBarContribution, CommandBarContributionActivated, CommandBarQueryChanged,
    ContributedCommandChosen, HostsLauncher, InlineTransitionRequested, LauncherDismissRequest,
    RendersLauncherPanel, RestoreKeyboardToStack, StackInPaneChosen, StartInlineTransition,
    StartInlineTransitionView, WorkspaceSelectionStateOps,
};
pub use lease::{LeaseGranted, LeaseMode, LeasePlugin, LeaseSet, PendingLease};
#[cfg(feature = "contracts")]
pub use notify::{AgentAttention, AgentDoneUnseen, BellReceived, OsNotify, TerminalAlertUnseen};
pub use operation::{
    Operation, OperationAdmitted, OperationBundle, OperationCompleted, OperationError,
    OperationKind, OperationPlugin, OperationPolicy, OperationRetained, OperationRetry,
    OperationRetryRequested, OperationRetryWaiting, OperationSet, OperationState, OperationTarget,
    OperationTargetRevision, OperationTargetRevisionOps, OperationTimeout,
    OperationValidationError, TargetedOperations,
};
pub use order::{Order, OrderPlugin, OrderPosition, OrderSet, ReorderRequest, Reordered};
#[cfg(all(host, feature = "host"))]
pub use overlay::{FixedWindowOverlay, OverlayShownInline, OverlayState, WindowOverlay};
#[cfg(feature = "contracts")]
pub use page_metadata::{PageIdentity, PageMetadata};
#[cfg(all(host, feature = "headless-host"))]
pub use page_open::{
    AgentOpenBeside, AgentPaneDirection, CefPageAttachRequest, NewTabRequest, OpenPolicy,
    OpenRequest, PageNavigation, PageNavigationOps, PageOpenDeferred, PageOpenError,
    PageOpenHandled, PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget, PageOpenTask,
    PageTransition,
};
pub use pipeline::{
    CommandSet, DomainSet, FinalizeSet, IngressSet, LayoutProjectionSet, LayoutSet,
    NativePresentationSet, PipelinePlugin, PointerSet, PresentSet, SessionSet, ToolCallSet,
    ToolOperationSet, ToolQuerySet,
};
pub use primitives::PrimitivesPlugin;
#[cfg(feature = "contracts")]
pub use process_id::ProcessId;
#[cfg(all(host, feature = "headless-host"))]
pub use process_id::ProcessPresentationRequest;
pub use profile_identity::{ProfileId, ProfileLabel};
pub use recents::{
    ArchiveConfig, ArchiveItem, ArchivePlugin, ArchiveRestored, ArchiveSet, ArchivedEntry,
    ArchivedItems, ClearArchived, ClearRecents, PinRecent, RecentEntry, RecentsConfig, RecentsList,
    RecentsPlugin, RecentsSet, RecordRecent, RemoveRecent, RestoreLatestArchived,
};
pub use rename::{Icon, RenamePlugin, RenameRequest, Renamed};
pub use resource_path::{ContentDigest, ContentDigestError, FilePath};
pub use revision::{BaseRevision, Revision};
pub use schedule::ScheduleExecutorPlugin;
pub use selection::{
    ClearSelection, CollectionSelectionPlugin, CollectionSelectionSet, PruneSelection, SelectAll,
    SelectRange, SelectRequest, SelectSingle, Selected, Selection, SelectionChanged, SelectionMode,
    SelectionPlugin, SelectionSet, ToggleSelection,
};
pub use shutdown::{
    Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPending, ShutdownPhase, ShutdownPlugin,
    ShutdownRequest, ShutdownSet, ShutdownState, ShutdownTimeout,
};
pub use status::{Busy, Failure, Loading, Progress, Ready, Retired, StatusPlugin};
#[cfg(feature = "store")]
pub use store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, DocumentPlugin,
    SchemaPlugin, StorePath, StorePlugin, StoreWriteRequest, StoreWriteResult,
};
pub use timestamp::{
    ActivateRequest, ArchiveRequest, ArchivedAt, CreatedAt, ExpiresAt, ExpiresAtOps,
    LastActivatedAt, LastActivatedAtOps, LastVisitedAt, TimestampPlugin, Touch, UnarchiveRequest,
    UnixMillis, UpdatedAt,
};
pub use toggle::{Disabled, Toggle, TogglePlugin, Toggled, TogglesPlugin};
#[cfg(feature = "ui")]
pub use ui::{
    RegisteredUiPermissions, UiEmitEvent, UiEmitJsonEvent, UiEmitPayload, UiEmitReceipt, UiEvent,
    UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiIpcSet, UiPageActivated, UiPageReady, UiReceiveRaw, UiSurface,
    UiWireFormat,
};
#[cfg(feature = "ui")]
pub use ui_state::{
    UiPlugin, UiState, UiStateEmitSet, UiStateFlushSet, UiStatePlugin, UiStateWrite, UiStateWriter,
};
pub use undo::{
    ClearUndo, DismissUndoToast, RecordUndo, RedoApplied, RedoRequest, UndoApplied, UndoConfig,
    UndoEntry, UndoPlugin, UndoRequest, UndoSet, UndoStack, UndoToast,
};
pub use update::{UpdateStage, UpdateState};
#[cfg(feature = "contracts")]
pub use workflow::ActiveWorkflowRun;
pub use workspace::WorkspaceKind;
#[cfg(all(host, feature = "headless-host"))]
pub use workspace::{ComputeFocusSet, LayoutStartupSet, StackCommandSet, TabCommandSet};

#[cfg(feature = "records")]
pub mod account;
#[cfg(all(host, feature = "host"))]
pub mod address;
#[cfg(all(host, feature = "headless-host"))]
pub mod agent;
pub mod appearance;
#[cfg(all(host, feature = "headless-host"))]
mod archive;
#[cfg(all(host, feature = "headless-host"))]
pub mod bookmark;
#[cfg(all(host, feature = "headless-host"))]
pub mod browser;
mod cascade_remove;
#[cfg(feature = "cli")]
pub mod cli;
mod component;
mod despawn_children;
mod dirty;
pub mod drag_drop;
mod error_handler;
#[cfg(feature = "contracts")]
pub mod event;
mod external_identity;
pub mod feedback;
#[cfg(all(feature = "ui", feature = "headless-host"))]
mod file_ui_state;
mod frame;
mod generation;
#[cfg(all(host, feature = "headless-host"))]
pub mod host_spawn;
mod identity;
#[cfg(all(host, feature = "host"))]
pub mod input;
pub mod interaction;
mod job_wake;
pub mod knowledge;
#[cfg(feature = "contracts")]
pub mod launcher;
#[cfg(all(host, feature = "host"))]
pub mod layout;
mod lease;
#[cfg(feature = "contracts")]
pub mod notify;
mod operation;
mod order;
#[cfg(all(host, feature = "host"))]
pub mod overlay;
#[cfg(all(host, feature = "host"))]
pub mod page;
#[cfg(feature = "ui")]
pub mod page_location;
#[cfg(feature = "contracts")]
pub mod page_metadata;
#[cfg(all(host, feature = "headless-host"))]
pub mod page_open;
pub mod pane;
pub mod pipeline;
mod platform;
mod primitives;
#[cfg(feature = "contracts")]
pub mod process_id;
#[cfg(all(host, feature = "headless-host"))]
pub mod profile;
mod profile_identity;
pub mod recents;
#[cfg(feature = "records")]
pub mod record;
mod rename;
mod resource_path;
pub mod revision;
mod schedule;
pub mod scroll;
#[cfg(all(host, feature = "headless-host"))]
pub mod search;
pub mod selection;
#[cfg(all(host, feature = "headless-host"))]
pub mod service;
#[cfg(feature = "contracts")]
pub mod session;
mod shutdown;
pub mod space;
mod status;
#[cfg(all(host, feature = "host"))]
mod storage;
#[cfg(feature = "store")]
pub mod store {
    pub use crate::workspace_store::{
        PageRestore, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest,
        WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore,
        WorkspaceStoreValidator, WorkspaceStoreValidators, WorkspaceStored, WorkspaceStoredPlugin,
    };
    pub use vmux_store::raw;
    pub use vmux_store::{
        App, AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, Dirty,
        DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentRecovered,
        DocumentReloadRequest, DocumentSaved, DocumentStoreConfig, DocumentStoreError,
        DocumentStorePhase, DocumentStoreSet, DocumentStoreState, DocumentWriteMode,
        FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
        FileStoreError, FileStorePlugin, FileStoreSet, PageViewPrefs, PageViewPrefsChanged,
        PageViewPrefsPlugin, PageViewPrefsSet, Phase, ReflectStoreValidator, RegisterDomainPlugin,
        ResetViewPrefs, RestoreValidationError, RestoreValidator, RestoreValidatorKind,
        RestoreValidatorOps, Save, Schema, SchemaPlugin, SetSortOrder, SetSplitRatio,
        SetViewDensity, SetViewFilter, State, StoreDomain, StorePath, StorePlugin, StoreScope,
        StoreTicket, StoreTicketClock, StoreValidator, StoreValidatorPlugin, StoreValidators,
        StoreWriteRequest, StoreWriteResult, ToggleColumnVisibility, TrackDomainPlugin,
        TypeRegistry, Types, ViewDensity, ViewPreference, With, WorldFilter,
    };
}
#[cfg(feature = "contracts")]
pub mod team;
#[cfg(feature = "contracts")]
pub mod terminal;
mod timestamp;
mod toggle;
pub mod types;
#[cfg(feature = "ui")]
pub mod ui;
#[cfg(feature = "ui")]
mod ui_state;
pub mod undo;
pub mod update;
#[cfg(feature = "clipboard")]
pub mod clipboard {
    pub use crate::platform::clipboard::Clipboard;
}
#[cfg(all(host, feature = "watch"))]
pub mod watch;
#[cfg(all(host, feature = "watch"))]
mod watch_runtime;
#[cfg(feature = "contracts")]
mod workflow;
pub mod workspace;
#[cfg(feature = "store")]
mod workspace_store;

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

        assert_sparse_set::<crate::Active>(&mut world);
        assert_sparse_set::<crate::KeyboardOwner>(&mut world);
        assert_sparse_set::<crate::PagePresented>(&mut world);
        assert_sparse_set::<crate::Collapsed>(&mut world);
        assert_sparse_set::<crate::Dirty>(&mut world);
        assert_sparse_set::<crate::Selected>(&mut world);
        assert_sparse_set::<crate::ContextMenuAnchor>(&mut world);
        assert_sparse_set::<crate::Stale>(&mut world);
        assert_sparse_set::<crate::Loading>(&mut world);
        assert_sparse_set::<crate::Ready>(&mut world);
        assert_sparse_set::<crate::Busy>(&mut world);
        assert_sparse_set::<crate::Retired>(&mut world);
        assert_sparse_set::<crate::OperationAdmitted>(&mut world);
        assert_sparse_set::<crate::OperationRetryWaiting>(&mut world);
        assert_sparse_set::<crate::OperationRetained>(&mut world);
        assert_sparse_set::<crate::Disabled>(&mut world);
        assert_sparse_set::<crate::ShutdownBarrier>(&mut world);
        assert_sparse_set::<crate::ShutdownPending>(&mut world);
        assert_sparse_set::<crate::space::PendingProject>(&mut world);
        assert_sparse_set::<crate::space::RepositoryNeedsWorktree>(&mut world);

        #[cfg(all(host, feature = "headless-host"))]
        {
            assert_sparse_set::<crate::PageTransition>(&mut world);
            assert_sparse_set::<crate::PageOpenHandled>(&mut world);
            assert_sparse_set::<crate::PageOpenDeferred>(&mut world);
            assert_sparse_set::<crate::bookmark::BookmarkTextInputActive>(&mut world);
            assert_sparse_set::<crate::bookmark::BookmarkContextMenuActive>(&mut world);
            assert_sparse_set::<crate::browser::SensitivePaneMask>(&mut world);
            assert_sparse_set::<crate::service::ServiceConnected>(&mut world);
        }

        #[cfg(all(host, feature = "host"))]
        {
            assert_sparse_set::<crate::OverlayShownInline>(&mut world);
            assert_sparse_set::<crate::page::PrewarmedPage>(&mut world);
            assert_sparse_set::<crate::layout::CloseRequiresConfirmation>(&mut world);
            assert_sparse_set::<crate::layout::Loading>(&mut world);
            assert_sparse_set::<crate::layout::CurrentSpace>(&mut world);
            assert_sparse_set::<crate::layout::SynchronizePanes>(&mut world);
            assert_sparse_set::<crate::layout::Retiring>(&mut world);
            assert_sparse_set::<crate::layout::SurfacePaintReady>(&mut world);
            assert_sparse_set::<crate::layout::SurfacePresentationReady>(&mut world);
            assert_sparse_set::<crate::layout::SurfaceTransitionReady>(&mut world);
            assert_sparse_set::<crate::layout::SurfaceHandoffFailed>(&mut world);
            assert_sparse_set::<crate::layout::SurfaceBlocked>(&mut world);
            assert_sparse_set::<crate::layout::SurfaceInteractionRestore>(&mut world);
            assert_sparse_set::<crate::layout::RetiredSurface>(&mut world);
        }

        #[cfg(feature = "ui")]
        {
            assert_sparse_set::<crate::UiIpcBlocked>(&mut world);
            assert_sparse_set::<crate::UiIpcReady>(&mut world);
        }

        #[cfg(feature = "records")]
        {
            assert_sparse_set::<crate::record::Deleted>(&mut world);
            assert_sparse_set::<crate::record::Dirty>(&mut world);
        }

        #[cfg(feature = "contracts")]
        assert_sparse_set::<crate::AgentDoneUnseen>(&mut world);

        #[cfg(all(host, feature = "watch"))]
        {
            assert_sparse_set::<crate::watch::Watching>(&mut world);
            assert_sparse_set::<crate::watch::WatchReset>(&mut world);
        }

        #[cfg(feature = "store")]
        assert_sparse_set::<crate::store::PageRestore>(&mut world);
    }
}
