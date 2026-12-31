pub use cef::{
    Browser, HostedPageBundle, LayoutCef, LayoutCefBundle, LayoutCefPlugin, LayoutCefStateSet,
    Loading, NavigationState, ReloadRevision,
};
pub use command_tool::{AgentInvokeCommand, CommandToolPlugin};
pub use pane::OpenBesideRequest;
pub use plugin::{ErrorPage, LayoutRuntimePlugin};
pub use stack::{CloseStackReason, CloseStackRequest};
pub use store::{LayoutRestoreCommitted, LayoutRestoreRequest, LayoutStoreSet};
pub use vmux_contract::ContributedCommandChosen;
pub use vmux_contract::launcher::LauncherDismissRequest;
pub use vmux_contract::layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest,
    CloseRequiresConfirmation, OpenInNewStackRequest, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    TerminalLayoutSpawnRequest,
};
pub use vmux_contract::layout::{Header, Open, PendingWebviewReveal};

pub mod active;
pub mod active_pane;
mod agent;
pub mod apply;
pub mod archive;
mod bookmark_bridge;
pub mod cef;
mod command;
mod command_bar_surface;
mod command_bridge;
pub mod command_tool;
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
pub(crate) mod window_buttons;
pub mod workspace_snapshot_publish;
pub mod worktree;
pub mod zen_peek;

mod swap;
mod webview_reveal;
mod zoom;

pub type LayoutUiStateUpdates = vmux_ecs::UiState<crate::state::LayoutUiState>;

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::World;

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
