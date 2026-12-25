use bevy::prelude::*;

pub use cef::{
    Browser, BrowserBundle, HostedPageBundle, LayoutCef, LayoutCefBundle, LayoutCefPlugin,
    LayoutCefStateSet, Loading, NavigationState, ReloadRevision,
};
pub use contract::LayoutContractPlugin;
pub use pane::OpenBesideRequest;
pub use plugin::{ErrorPage, LayoutRuntimePlugin};
pub use stack::{CloseStackReason, CloseStackRequest};
pub use store::{LayoutRestoreCommitted, LayoutRestoreRequest, LayoutStoreSet};
pub use vmux_ecs::ContributedCommandChosen;
pub use vmux_ecs::launcher::LauncherDismissRequest;
pub use vmux_ecs::layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest,
    CloseRequiresConfirmation, OpenInNewStackRequest, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    TerminalLayoutSpawnRequest,
};
pub use webview_reveal::PendingWebviewReveal;

pub mod active;
pub mod active_pane;
mod agent;
pub mod apply;
pub mod archive;
mod bookmark_bridge;
pub mod cef;
mod command;
pub mod contract;
pub mod hosted_page;
pub mod overlay;
pub mod page_context;
pub mod page_slot;
pub mod pane;
pub mod placement;
pub mod plugin;
pub mod presentation;
pub mod profile;
pub mod projection;
pub mod side_sheet;
pub mod snapshot;
pub mod space;
pub mod stack;
pub mod state_source;
mod store;
pub mod tab;
pub mod target;
pub mod toggle;
pub mod tool;
pub mod warm_page;
pub mod window;
mod window_buttons;
pub mod workspace_snapshot;
pub mod workspace_snapshot_publish;
pub mod worktree;
pub mod zen_peek;

mod swap;
mod webview_reveal;
mod zoom;

pub type LayoutUiStateUpdates = vmux_ecs::UiState<crate::state::LayoutUiState>;

#[derive(Component, Reflect, Default)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout"]
pub struct Open;

#[derive(Component)]
pub struct Header;

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::component::StorageType;

    #[test]
    fn private_host_transition_components_use_sparse_set_storage() {
        let mut world = World::new();
        for id in [
            world.register_component::<toggle::LayoutTransition>(),
            world.register_component::<zoom::PaneZoomTransition>(),
        ] {
            assert_eq!(
                world.components().get_info(id).unwrap().storage_type(),
                StorageType::SparseSet
            );
        }
    }
}
