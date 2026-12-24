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
pub use webview_reveal::PendingWebviewReveal;

pub mod active;
pub mod active_pane;
mod agent;
pub mod apply;
pub mod archive;
mod bookmark_bridge;
pub mod cef;
mod checkout;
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
    pub startup_dir: Option<std::path::PathBuf>,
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
