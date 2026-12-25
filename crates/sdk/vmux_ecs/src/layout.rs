use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

pub use pane::{
    LeafPane, OpenBesideRequest, PANE_GAP_PX, Pane, PaneBundle, PaneId, PaneSize, PaneSplit,
    PaneSplitDirection, PaneSplitGaps, PlaceStackRequest, PlacementAdmissionSet,
    PlacementCommitSet, PlacementStarting, SiblingDirection, SpawnCounter, SpawnSeq, StackPlaced,
    SynchronizePanes,
};
pub use projection::{
    ExtensionLayoutProjection, ExtensionPopupProjection, ExtensionPopupSizeProjection,
    ProjectProjection, SpaceFormProjection, SpacesProjection,
};
pub use space::{
    CurrentSpace, EffectiveStartupDir, FocusedSpace, SideSheetSectionsExpanded, Space, SpaceBundle,
    SpaceHierarchy, SpaceId, SpaceOfPane, SpaceOfflineMode, SpaceProfile,
};
pub use stack::{
    ActivatePane, ActiveStack, ActiveTabParam, CloseRequest, CloseStackReason, CloseStackRequest,
    FocusRequest, FocusedStack, LayoutFocus, LiveStack, MoveRequest, ProfileId, Stack,
};
pub use surface::{
    Ack, AckKind, Browser, Current, HandoffCommitSet, HostedPageBundle, HostedSurface, LayoutCef,
    Loading, NavigationState, Phase, Readiness, ReloadRevision, RendererPool, RetiredSurface,
    StackSurface, SurfaceBlocked, SurfaceCancelRequest, SurfaceHandoff, SurfaceHandoffFailed,
    SurfaceInteractionRestore, SurfaceOpacity, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady, Transition, WarmPageReservation, WarmPageSpare,
};
pub use tab::{
    Context, Layer, LayerOps, LiveTab, PendingWorkspaceSelection, ProjectDirPath, Retiring, Tab,
    TabCustomName, TabDirDecided, TabHierarchy, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
pub use target::{LayoutTargetError, LayoutTargets, ResolvedLayoutTarget};
pub use window::{
    FocusedWindow, Main, MainColumn, VmuxWindow, WindowGeometry, WindowHierarchy, WindowHost,
    WindowScope,
};

pub mod pane;
pub mod projection;
pub mod space;
pub mod stack;
pub mod surface;
pub mod tab;
pub mod target;
pub mod window;

pub struct LayoutContractPlugin;

impl Plugin for LayoutContractPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<crate::launcher::LauncherDismissRequest>()
            .add_message::<ActivatePane>()
            .add_message::<BrowserGoBackRequest>()
            .add_message::<BrowserGoForwardRequest>()
            .add_message::<BrowserNavigateRequest>()
            .add_message::<CloseStackRequest>()
            .add_message::<crate::ContributedCommandChosen>()
            .add_message::<crate::NewTabRequest>()
            .add_message::<OpenBesideRequest>()
            .add_message::<OpenInNewStackRequest>()
            .add_message::<LayoutRestoreRequest>()
            .add_message::<LayoutRestoreCommitted>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_message::<TerminalLayoutSpawnRequest>();
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct CloseRequiresConfirmation;

#[derive(Message, Clone, Debug)]
pub struct TerminalLayoutSpawnRequest {
    pub stack: Entity,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabLayoutSpawnContent {
    pub url: Option<String>,
    pub pending_prompt: Option<String>,
}

impl TabLayoutSpawnContent {
    pub fn startup_url_or_prompt() -> Self {
        Self::default()
    }

    pub fn url(url: impl Into<String>, pending_prompt: Option<String>) -> Self {
        Self {
            url: Some(url.into()),
            pending_prompt,
        }
    }
}

#[derive(Message, Clone, Debug)]
pub struct TabLayoutSpawnRequest {
    pub space: Entity,
    pub primary_window: Entity,
    pub name: Option<String>,
    pub startup_dir: Option<PathBuf>,
    pub content: TabLayoutSpawnContent,
    pub clear_pending_stack: bool,
    pub focus: bool,
    pub retire_tab: Option<Entity>,
}

#[derive(Message, Clone)]
pub struct BrowserNavigateRequest {
    pub url: String,
    pub pane: Option<String>,
    pub request_id: Option<[u8; 16]>,
    pub new_stack: bool,
    pub profile: Option<String>,
}

#[derive(Message, Clone)]
pub struct BrowserGoBackRequest {
    pub pane: Option<String>,
}

#[derive(Message, Clone)]
pub struct BrowserGoForwardRequest {
    pub pane: Option<String>,
}

#[derive(Message, Clone)]
pub struct OpenInNewStackRequest {
    pub url: String,
}

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreRequest;

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreCommitted;

#[derive(Component, Default)]
pub struct StateRevision(pub u64);

#[derive(Component, Default)]
pub struct LayoutGeometryRevision(pub u64);

#[derive(Component)]
pub struct ProjectionReceipt<T: Send + Sync + 'static> {
    pub revision: u64,
    pub body: String,
    payload: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> ProjectionReceipt<T> {
    pub fn new(revision: u64, body: String) -> Self {
        Self {
            revision,
            body,
            payload: PhantomData,
        }
    }
}
