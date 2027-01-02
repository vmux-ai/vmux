use bevy_app::{App, Plugin};
use vmux_contract::knowledge::{
    ExpandedKnowledgeDirs, KnowledgeAgentPlugin, KnowledgeBridgePlugin, KnowledgeToolPlugin,
};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::page::PageManifestPlugin;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "knowledge",
    component = vmux_editor::ui::Page,
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_contract::event::FileUiState,
        vmux_contract::event::ProjectNavigation,
        vmux_api::input::KeyClaimsUiState,
        vmux_api::page_location::PageLocationUiState
    ],
    dom_group = "editor",
    subtree,
    reactive_takes,
    takes = vmux_contract::WorkspaceKind
)]
pub(crate) struct KnowledgePage;

pub(crate) struct KnowledgePagePlugin;

impl Plugin for KnowledgePagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            KnowledgePage::plugin(),
            PageManifestPlugin::new(KnowledgePage::manifest()),
            KnowledgeToolPlugin,
            KnowledgeAgentPlugin,
            KnowledgeBridgePlugin,
            WorkspaceStoredPlugin::<ExpandedKnowledgeDirs>::default(),
        ));
    }
}
