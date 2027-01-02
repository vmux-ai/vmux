#[cfg(feature = "contracts")]
pub use appearance::AppearanceState;
pub use appearance::{ColorScheme, ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme};
#[cfg(feature = "headless-host")]
pub use archive::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
#[cfg(feature = "contracts")]
pub use component::PendingPromptAttachments;
pub use component::{
    Bookmark, BookmarkOrder, Folder, GlobalStartupDir, GlobalStartupUrl, HandlesPaneFontZoom,
    HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest, PaneRestartRequest, PendingPrompt,
    Terminal, TransitionType, TuiWindow, Url, Visit, VisitCount, VisitedUrl,
};
#[cfg(all(feature = "ui", feature = "headless-host"))]
pub use file_ui_state::{FileUiStateUpdates, FileUiStateWrite};
#[cfg(feature = "headless-host")]
pub use launcher::{
    CommandBarContribution, CommandBarQueryChanged, ContributedCommandChosen,
    ContributionActivated, HostsLauncher, InlineTransitionRequested, LauncherDismissRequest,
    RendersLauncherPanel, RestoreKeyboardToStack, StackInPaneChosen, StartInlineTransition,
    StartInlineTransitionView,
};
#[cfg(feature = "contracts")]
pub use notify::{AgentAttention, AgentDoneUnseen, BellReceived, OsNotify, TerminalAlertUnseen};
#[cfg(feature = "host")]
pub use overlay::{FixedWindowOverlay, OverlayShownInline, OverlayState, WindowOverlay};
#[cfg(feature = "headless-host")]
pub use page_open::{
    AgentOpenBeside, AgentPaneDirection, CefPageAttachRequest, NewTabRequest, OpenPolicy,
    OpenRequest, PageNavigation, PageOpenDeferred, PageOpenError, PageOpenHandled, PageOpenId,
    PageOpenRequest, PageOpenSet, PageOpenTarget, PageOpenTask, PageTransition,
};
pub use profile_identity::{ProfileId, ProfileLabel};
pub use update::{UpdateStage, UpdateState};
pub use vmux_ecs::Pin;
#[cfg(feature = "headless-host")]
pub use vmux_manifest::EffectiveStartupUrl;
#[cfg(feature = "contracts")]
pub use workflow::ActiveWorkflowRun;
pub use workspace::{
    ComputeFocusSet, LayoutStartupSet, StackCommandSet, TabCommandSet, WorkspaceKind,
};
#[cfg(feature = "store")]
pub use workspace_store::{
    PageRestore, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest, WorkspaceRestore,
    WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore, WorkspaceStoreValidator,
    WorkspaceStored, WorkspaceStoredPlugin,
};

#[cfg(feature = "records")]
pub mod account;
#[cfg(feature = "host")]
pub mod address;
#[cfg(feature = "host")]
pub mod address_scope;
#[cfg(feature = "headless-host")]
pub mod agent;
pub mod appearance;
#[cfg(feature = "headless-host")]
pub mod archive;
#[cfg(feature = "headless-host")]
pub mod bookmark;
#[cfg(feature = "headless-host")]
pub mod browser;
#[cfg(feature = "settings")]
pub mod capture;
#[cfg(feature = "host")]
pub mod command_bar;
pub mod component;
#[cfg(feature = "contracts")]
pub mod event;
#[cfg(all(feature = "ui", feature = "headless-host"))]
mod file_ui_state;
#[cfg(feature = "host")]
pub mod git_ui;
#[cfg(feature = "contracts")]
pub mod git_url;
pub mod knowledge;
#[cfg(feature = "contracts")]
pub mod launcher;
pub mod layout;
#[cfg(feature = "contracts")]
pub mod notify;
#[cfg(feature = "host")]
pub mod overlay;
#[cfg(feature = "host")]
pub mod page;
#[cfg(feature = "headless-host")]
pub mod page_open;
pub mod pane;
pub mod profile_identity;
#[cfg(feature = "headless-host")]
pub mod service;
#[cfg(feature = "contracts")]
pub mod session;
#[cfg(feature = "setting")]
pub mod setting;
pub mod space;
#[cfg(feature = "store")]
pub mod store {
    pub use crate::workspace_store::{
        PageRestore, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest,
        WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore,
        WorkspaceStoreValidator, WorkspaceStored, WorkspaceStoredPlugin,
    };
}
#[cfg(feature = "contracts")]
pub mod team;
#[cfg(feature = "contracts")]
pub mod terminal;
pub mod update;
#[cfg(feature = "vault")]
pub mod vault;
#[cfg(feature = "contracts")]
pub mod workflow;
pub mod workspace;
#[cfg(feature = "store")]
pub mod workspace_store;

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

        assert_sparse_set::<crate::space::PendingProject>(&mut world);
        assert_sparse_set::<crate::space::RepositoryNeedsWorktree>(&mut world);
        assert_sparse_set::<crate::layout::Open>(&mut world);
        assert_sparse_set::<crate::layout::LayoutHidden>(&mut world);
        assert_sparse_set::<crate::layout::PendingWebviewReveal>(&mut world);

        #[cfg(feature = "contracts")]
        assert_sparse_set::<crate::AgentDoneUnseen>(&mut world);

        #[cfg(feature = "headless-host")]
        {
            assert_sparse_set::<crate::bookmark::BookmarkTextInputActive>(&mut world);
            assert_sparse_set::<crate::bookmark::BookmarkContextMenuActive>(&mut world);
            assert_sparse_set::<crate::PageOpenHandled>(&mut world);
            assert_sparse_set::<crate::PageOpenDeferred>(&mut world);
            assert_sparse_set::<crate::browser::SensitivePaneMask>(&mut world);
        }

        #[cfg(feature = "host")]
        {
            assert_sparse_set::<crate::OverlayShownInline>(&mut world);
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

        #[cfg(feature = "store")]
        assert_sparse_set::<crate::PageRestore>(&mut world);
    }
}
