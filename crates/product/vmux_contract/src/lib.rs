#[cfg(feature = "contracts")]
pub use appearance::AppearanceState;
pub use appearance::{ColorScheme, ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme};
#[cfg(feature = "headless-host")]
pub use archive::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
#[cfg(feature = "host")]
pub use overlay::{FixedWindowOverlay, OverlayShownInline, OverlayState, WindowOverlay};
pub use profile_identity::{ProfileId, ProfileLabel};
pub use update::{UpdateStage, UpdateState};
#[cfg(feature = "contracts")]
pub use workflow::ActiveWorkflowRun;
#[cfg(feature = "store")]
pub use workspace_store::{
    PageRestore, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest, WorkspaceRestore,
    WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore, WorkspaceStoreValidator,
    WorkspaceStoreValidators, WorkspaceStored, WorkspaceStoredPlugin,
};

#[cfg(feature = "records")]
pub mod account;
#[cfg(feature = "headless-host")]
pub mod agent;
pub mod appearance;
#[cfg(feature = "headless-host")]
pub mod archive;
#[cfg(feature = "headless-host")]
pub mod bookmark;
#[cfg(feature = "host")]
pub mod browser;
#[cfg(feature = "host")]
pub mod command_bar;
#[cfg(feature = "contracts")]
pub mod git_url;
pub mod knowledge;
pub mod layout;
#[cfg(feature = "host")]
pub mod overlay;
pub mod profile_identity;
#[cfg(feature = "headless-host")]
pub mod service;
#[cfg(feature = "contracts")]
pub mod session;
pub mod space;
#[cfg(feature = "store")]
pub mod store {
    pub use crate::store_schedule::StoreSchedulePlugin;
    pub use crate::workspace_store::{
        PageRestore, StoreDirty, WorkspaceCommitCompleted, WorkspaceCommitRequest,
        WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceSaveRequest, WorkspaceStore,
        WorkspaceStoreValidator, WorkspaceStoreValidators, WorkspaceStored, WorkspaceStoredPlugin,
    };
}
#[cfg(feature = "store")]
mod store_schedule;
#[cfg(feature = "contracts")]
pub mod team;
#[cfg(feature = "contracts")]
pub mod terminal;
pub mod update;
#[cfg(feature = "contracts")]
pub mod workflow;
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

        #[cfg(feature = "headless-host")]
        {
            assert_sparse_set::<crate::bookmark::BookmarkTextInputActive>(&mut world);
            assert_sparse_set::<crate::bookmark::BookmarkContextMenuActive>(&mut world);
        }

        #[cfg(feature = "host")]
        assert_sparse_set::<crate::OverlayShownInline>(&mut world);

        #[cfg(feature = "store")]
        assert_sparse_set::<crate::PageRestore>(&mut world);
    }
}
