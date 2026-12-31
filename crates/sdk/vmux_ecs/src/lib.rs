extern crate self as vmux_ecs;

pub use bevy_ecs;

pub use vmux_macro::channels;
pub use vmux_macro::component;
pub use vmux_macro::phantom_default;
pub use vmux_macro::plugin;
pub use vmux_macro::system_set;
pub use vmux_macro::types;

#[cfg(feature = "runner")]
pub use runner::{AppRunner, HeadlessTokioRunner, ParkOutcome, RunnerHandle, RunnerPlugin};
#[cfg(feature = "winit")]
pub use runner::{WinitWake, WinitWakePlugin};
pub use task::{
    AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, AsyncTask, TaskApply, TaskError, TaskFailure,
    TaskOutcome, TaskPlugin, TaskSet, TaskState, TaskToken, TaskWake, TaskWaker,
};
#[cfg(feature = "tokio")]
pub use task::{AsyncRuntime, AsyncRuntimePlugin, AsyncTaskHandle, AsyncTaskOutcome};

pub use appearance::{ColorScheme, ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme};
pub use bevy_ecs::error::{
    BevyError, ContextExt, ErrorContext, ErrorHandler, FallbackErrorHandler, Result as EcsResult,
    ResultSeverityExt, Severity,
};
pub use cascade_remove::CascadeRemovePlugin;
pub use component::{
    Active, BypassKeymap, CheckUpdatesRequest, Collapsed, CollectionView, CommandCaller, Cwd,
    Description, EntityTarget, EntityTargetOps, HostShell, JsonArguments, KeyboardOwner,
    PagePresented, Pin, RegistrationOrder, Uuid, WindowFullscreen, WindowFullscreenSet,
};
#[cfg(feature = "contracts")]
pub use component::{ProcessAnchor, ProcessAnchorError};
pub use dirty::{Dirty, DirtyPlugin, DirtySet};
pub use drag_drop::{
    ActiveDrag, CancelDrag, CompleteDrop, DragCancelled, DragDropPlugin, DragDropSet, DragItem,
    DragKind, DragPayload, DragSession, DragStarted, DragTarget, DropCompleted, StartDrag,
    UpdateDragTarget,
};
pub use error_handler::ErrorHandlerPlugin;
pub use external_identity::{
    ExternalIdentity, ExternalIdentityIndex, ExternalIdentityIndexSet, IdentityPlugin,
};
pub use feedback::{
    ConfirmPromptOpened, ConfirmPromptPlugin, ConfirmPromptResolved, ConfirmPromptSet,
    ConfirmPromptState, ConfirmRequest, DismissAllToasts, DismissToast, FeedbackPlugin,
    OpenConfirmPrompt, PushToast, ResolveConfirmPrompt, ToastActionTriggered, ToastConfig,
    ToastEntry, ToastPlugin, ToastQueue, ToastSet, ToastSeverity, TriggerToastAction,
    UndoToastBridgePlugin, UndoToastBridgeSet,
};
pub use frame::{FrameSchedulePlugin, FrameSet};
pub use generation::{
    AtGeneration, AtGenerationOps, Generation, GenerationOps, GenerationPlugin, GenerationSet,
    GlobalSequence, SequenceCounter, Stale,
};
pub use hydration::{
    FeatureHydrationPlugin, PageFirstOpened, PageHydration, PageHydrationCompleted,
    PageHydrationRequest, PageHydrationSet, PageHydrationState,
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
pub use lease::{LeaseGranted, LeaseMode, LeasePlugin, LeaseSet, PendingLease};
#[cfg(feature = "contracts")]
pub use notify::OsNotify;
pub use operation::{
    Operation, OperationAdmitted, OperationBundle, OperationCompleted, OperationError,
    OperationKind, OperationPlugin, OperationPolicy, OperationRetained, OperationRetry,
    OperationRetryRequested, OperationRetryWaiting, OperationSet, OperationState, OperationTarget,
    OperationTargetRevision, OperationTargetRevisionOps, OperationTimeout,
    OperationValidationError, TargetedOperations,
};
pub use order::{Order, OrderPlugin, OrderPosition, OrderSet, ReorderRequest, Reordered};
#[cfg(feature = "contracts")]
pub use page_metadata::{PageIdentity, PageMetadata};
#[cfg(all(host, feature = "headless-host"))]
pub use page_open::{PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget, PageTransition};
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
pub use timestamp::{
    ActivateRequest, ArchiveRequest, ArchivedAt, CreatedAt, ExpiresAt, ExpiresAtOps,
    LastActivatedAt, LastActivatedAtOps, LastVisitedAt, TimestampPlugin, Touch, UnarchiveRequest,
    UnixMillis, UpdatedAt,
};
pub use toggle::{Disabled, Toggle, TogglePlugin, Toggled, TogglesPlugin};
#[cfg(feature = "ui")]
pub use ui::{
    RegisteredUiPermissions, UiEmitEvent, UiEmitJsonEvent, UiEmitPayload, UiEmitReceipt, UiEvent,
    UiEventMessagePlugin, UiEventPlugin, UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiIpcSet, UiPageActivated,
    UiPageReady, UiReceiveRaw, UiSurface, UiWireFormat,
};
#[cfg(feature = "ui")]
pub use ui_state::{
    UiPlugin, UiState, UiStateEmitSet, UiStateFlushSet, UiStateMapPlugin, UiStatePlugin,
    UiStateWrite, UiStateWriter,
};
pub use undo::{
    ClearUndo, DismissUndoToast, RecordUndo, RedoApplied, RedoRequest, UndoApplied, UndoConfig,
    UndoEntry, UndoPlugin, UndoRequest, UndoSet, UndoStack, UndoToast,
};

pub mod appearance;
mod cascade_remove;
pub mod channel;
#[cfg(feature = "cli")]
pub mod cli;
mod component;
mod dirty;
pub mod drag_drop;
mod error_handler;
mod external_identity;
pub mod feedback;
mod frame;
mod generation;
#[cfg(all(host, feature = "headless-host"))]
pub mod host_spawn;
mod hydration;
mod identity;
#[cfg(all(host, feature = "host"))]
pub mod input;
pub mod interaction;
mod job_wake;
mod lease;
#[cfg(feature = "contracts")]
pub mod notify;
mod operation;
mod order;
#[cfg(all(host, feature = "host"))]
pub mod page;
#[cfg(feature = "ui")]
pub mod page_location;
#[cfg(feature = "contracts")]
pub mod page_metadata;
#[cfg(all(host, feature = "headless-host"))]
pub mod page_open;
pub mod pipeline;
mod platform;
mod primitives;
#[cfg(feature = "contracts")]
pub mod process_id;
pub mod recents;
#[cfg(feature = "records")]
pub mod record;
mod rename;
mod resource_path;
pub mod revision;
#[cfg(feature = "runner")]
pub mod runner;
mod schedule;
pub mod scroll;
#[cfg(all(host, feature = "headless-host"))]
pub mod search;
pub mod selection;
mod shutdown;
mod status;
#[cfg(all(host, feature = "host"))]
mod storage;
pub mod task;
pub mod time;
mod timestamp;
mod toggle;
pub mod types;
#[cfg(feature = "ui")]
pub mod ui;
#[cfg(feature = "ui")]
mod ui_state;
pub mod undo;
#[cfg(feature = "clipboard")]
pub mod clipboard {
    pub use crate::platform::clipboard::Clipboard;
}
#[cfg(all(host, feature = "watch"))]
pub mod watch;
#[cfg(all(host, feature = "watch"))]
mod watch_runtime;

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

        #[cfg(all(host, feature = "headless-host"))]
        assert_sparse_set::<crate::PageTransition>(&mut world);

        #[cfg(all(host, feature = "host"))]
        assert_sparse_set::<crate::page::PrewarmedPage>(&mut world);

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

        #[cfg(all(host, feature = "watch"))]
        {
            assert_sparse_set::<crate::watch::Watching>(&mut world);
            assert_sparse_set::<crate::watch::WatchReset>(&mut world);
        }
    }
}
