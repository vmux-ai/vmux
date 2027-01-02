#[cfg(feature = "ecs")]
use std::hash::Hash;

#[cfg(feature = "ecs")]
pub use crate::MinimalPlugins;
#[cfg(feature = "mobile")]
pub use crate::MobilePlugins;
#[cfg(any(feature = "http", feature = "transport"))]
pub use crate::ServerPlugins;
#[cfg(feature = "window")]
pub use crate::{DefaultPlugins, DesktopConfig, DesktopPlugin, WindowPlugins};
pub use bevy_app::{
    App, AppExit, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, PreStartup, PreUpdate,
    Startup, Update,
};

#[cfg(any(feature = "ui", feature = "page", feature = "http", feature = "test"))]
pub use crate::api::{
    BinEvent, HostEvent, UiEvent as UiEventContract, UiEventPermissions, UiStateFrame, UiStatePatch,
};
#[cfg(feature = "http")]
pub use crate::{WebConfig, WebDocument, WebPlugin, WebRequest};
#[cfg(feature = "db")]
pub use vmux_db::{DbPlugin, Location as DbLocation, State as DbState};
#[cfg(feature = "deeplink")]
pub use vmux_deeplink::DeepLinkPlugin;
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
#[cfg(any(
    feature = "window",
    feature = "web",
    feature = "tui",
    feature = "server"
))]
pub use vmux_ecs::{AsyncRuntime, RunnerPlugin};
#[cfg(feature = "ecs")]
pub use vmux_ecs::{
    Busy, Dirty, DirtyPlugin, ErrorHandlerPlugin, Failure, FilePath, FrameSchedulePlugin, FrameSet,
    Generation, GenerationPlugin, IdentityIndex, IdentityIndexPlugin, LeasePlugin, Loading,
    Operation, OperationBundle, OperationCompleted, OperationPlugin, OperationPolicy,
    OperationState, Progress, Ready, Retired, Revision, SelectRequest, Selected, Selection,
    SelectionChanged, SelectionMode, SelectionPlugin, ShutdownPlugin, ShutdownRequest,
    StatusPlugin,
};
#[cfg(any(feature = "ui", feature = "page", feature = "http", feature = "test"))]
pub use vmux_ecs::{
    UiEmitEvent, UiEvent, UiIpcReady, UiPageActivated, UiPageReady, UiPlugin, UiState,
    UiStateEmitSet, UiStateFlushSet, UiStateWrite, UiStateWriter,
};
#[cfg(feature = "http")]
pub use vmux_http::{Responder, Response, WebSession};
#[cfg(feature = "jobs")]
pub use vmux_job::{
    CancelToken, JobSet, JobWake, JobsPlugin, Lane, WorkerRuntime, WorkerTaskAttempt,
    WorkerTaskPlugin, WorkerTaskSpawned,
};
#[cfg(feature = "window")]
pub use vmux_macro::menu;
#[cfg(feature = "page")]
pub use vmux_macro::page;
#[cfg(feature = "store")]
pub use vmux_macro::store;
#[cfg(feature = "ecs")]
pub use vmux_macro::{channels, component, phantom_default, plugin, system_set};
#[cfg(any(feature = "ui", feature = "page", feature = "http", feature = "test"))]
pub use vmux_macro::{contract, host_event, string_id, ui_event, ui_state, ui_state_patch};
#[cfg(feature = "os")]
pub use vmux_os::OsPlugin;
#[cfg(feature = "page")]
pub use vmux_page::{
    Appearance as PageAppearance, Bounds as PageBounds, FocusRequest as PageFocusRequest,
    HostConfig as PageHostConfig, HostMode as PageHostMode, HostedPage, HostedPagePlugin,
    Lifecycle as PageLifecycle, Page, PageHostSet, PagePlugin, Placement as PagePlacement,
    Registration as PageRegistration, Root as PageRoot, ScriptRequest as PageScriptRequest,
    Stylesheet as PageStylesheet,
};
#[cfg(feature = "mobile")]
pub use vmux_page::{MobileConfig, MobilePagePlugin, MobileRuntime};
#[cfg(feature = "query")]
pub use vmux_query::{
    Client as QueryClient, FetchNextPage, FetchRequest as QueryFetchRequest, InfiniteQueryClient,
    InfiniteQueryKey, InfiniteQueryPlugin, InfiniteQuerySubscription,
    Invalidate as QueryInvalidate, InvalidateTag as QueryInvalidateTag, Key as QueryKey,
    MutationPlugin, MutationRequest, PagedListSnapshot, Phase as QueryPhase, Policy as QueryPolicy,
    QueryPlugin, QuerySet, Snapshot as QuerySnapshot, Subscription as QuerySubscription,
    Tags as QueryTags,
};
#[cfg(feature = "secret")]
pub use vmux_secret::SecretPlugin;
#[cfg(feature = "store")]
pub use vmux_store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, DocumentPlugin, FilePath as StorePath, SchemaPlugin,
    StorePlugin, WriteOutcome, WriteRequest,
};
#[cfg(feature = "test")]
pub use vmux_test::{
    App as TestApp, Driver as TestDriver, PageHandle as TestPageHandle, RecordedUiState,
    TestPagePlugin, UiStateRecorderPlugin,
};
#[cfg(feature = "ui")]
pub use vmux_ui::hooks::{
    DeferredSend, EventListenerError, StateBinding, send as send_ui_event,
    use_keyed_versioned_effect, use_selector, use_theme, use_ui_state, use_versioned_effect,
};
#[cfg(feature = "ui")]
pub use vmux_ui::nav::{NavigationPlugin, RouterPlugin};
#[cfg(feature = "desktop")]
pub use vmux_window::menu::NativeMenuPlugin;
#[cfg(feature = "window")]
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

#[cfg(feature = "ecs")]
pub trait EcsData: Send + Sync + 'static {}

#[cfg(feature = "ecs")]
impl<T: Send + Sync + 'static> EcsData for T {}

#[cfg(feature = "ecs")]
pub trait EcsValue: EcsData + Clone {}

#[cfg(feature = "ecs")]
impl<T: EcsData + Clone> EcsValue for T {}

#[cfg(feature = "ecs")]
pub trait EcsKey: EcsValue + Eq + Hash {}

#[cfg(feature = "ecs")]
impl<T: EcsValue + Eq + Hash> EcsKey for T {}

#[cfg(feature = "ecs")]
pub trait EcsComponent: Component + EcsValue + Default {}

#[cfg(feature = "ecs")]
impl<T: Component + EcsValue + Default> EcsComponent for T {}

#[cfg(feature = "ecs")]
pub trait EcsResource: Resource + EcsValue + Default {}

#[cfg(feature = "ecs")]
impl<T: Resource + EcsValue + Default> EcsResource for T {}
