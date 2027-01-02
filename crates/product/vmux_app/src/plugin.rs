#[cfg(all(feature = "runtime", not(target_os = "ios")))]
pub use crate::runtime::VmuxRuntimePlugin;
#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin};
#[cfg(all(feature = "ecs", feature = "store"))]
use bevy_app::{Last, Update};
#[cfg(any(
    feature = "desktop",
    feature = "daemon",
    feature = "cli",
    feature = "mobile"
))]
use bevy_app::{PluginGroup, PluginGroupBuilder};
#[cfg(feature = "daemon")]
use vmux_account::flags::ReleaseFlagsPlugin;
#[cfg(feature = "desktop")]
use vmux_contract::vault::VaultAgentPlugin;
#[cfg(all(feature = "ecs", feature = "store"))]
use vmux_ecs::bevy_ecs::schedule::IntoScheduleConfigs;
#[cfg(feature = "ecs")]
use vmux_ecs::time::TimePlugin;
#[cfg(all(feature = "ecs", feature = "store"))]
use vmux_ecs::{FrameSet, ShutdownSet};
#[cfg(feature = "desktop")]
use vmux_manifest::manifest::ManifestPlugin;
#[cfg(all(feature = "ecs", feature = "store"))]
use vmux_store::{AutoSaveSet, DocumentStoreSet};
#[cfg(feature = "desktop")]
use vmux_window::menu::{MenuPlugin, NativeMenuPlugin};

#[cfg(test)]
mod tests;

#[cfg(any(feature = "desktop", feature = "cli"))]
#[vmux_manifest::manifest("vmux.ron")]
pub struct Feature;

#[cfg(feature = "desktop")]
pub struct DesktopAppPlugins;

#[cfg(feature = "desktop")]
impl PluginGroup for DesktopAppPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>()
            .add(VmuxEcsPlugin)
            .add(vmux_job::JobsPlugin)
            .add(vmux_project::ProjectPlugin)
            .add(vmux_lsp::LspPlugin)
            .add(vmux_flex::FlexPlugin)
            .add(MenuPlugin)
            .add(NativeMenuPlugin);
        #[cfg(not(target_os = "ios"))]
        let builder = builder.add(VmuxRuntimePlugin);
        builder
            .add(vmux_account::AccountPlugin::default())
            .add(crate::features_page::FeaturesPagePlugin)
            .add(vmux_command::CommandPlugin { command_bar: true })
            .add(vmux_setting::SettingPlugin)
            .add(crate::setting_page::SettingPagePlugin)
            .add(vmux_session::SessionPlugin)
            .add(vmux_layout::LayoutPlugin)
            .add(vmux_shell::LayoutRuntimePlugin)
            .add(ManifestPlugin::new(Feature::MANIFEST))
            .add(vmux_mcp::McpPlugin)
            .add(crate::tools_page::ToolsPagePlugin)
            .add(vmux_bookmark::BookmarkPlugin)
            .add(vmux_input::InputPlugin)
            .add(vmux_vault::VaultPlugin)
            .add(VaultAgentPlugin)
            .add(crate::vault_page::VaultPagePlugin)
            .add(vmux_workflow::WorkflowPlugin)
            .add(crate::workflow_page::WorkflowPagePlugin)
            .add(vmux_board::TasksPlugin)
            .add(vmux_annotation::AnnotationPlugin)
            .add(vmux_terminal::TerminalPlugin)
            .add(vmux_knowledge::KnowledgePlugin)
            .add(vmux_explorer::ExplorerPlugin)
            .add(crate::projects_page::ProjectsPage::plugin())
            .add(vmux_editor::EditorPlugin)
            .add(crate::knowledge_page::KnowledgePagePlugin)
            .add(vmux_extension::ExtensionPlugin::default())
            .add(crate::git_page::GitPlugin)
            .add(vmux_gallery::GalleryPlugin)
            .add(crate::gallery_page::GalleryPagePlugin)
            .add(crate::inspect_probe::VmuxInspectPlugin)
            .add(vmux_inspector::InspectorPlugin)
            .add(crate::inspector_page::InspectorPagePlugin)
            .add(vmux_agent::AcpPlugin)
            .add(vmux_history::HistoryPlugin)
            .add(vmux_container::ContainerPlugin::default())
            .add(crate::container_page::ContainerPagePlugin)
            .add(vmux_simulator::SimulatorPlugin {
                stream_origin: Some("vmux://simulator".to_string()),
                ..Default::default()
            })
            .add(crate::simulator_page::SimulatorPagePlugin)
            .add(vmux_shortcut::ShortcutPlugin::default())
            .add(crate::shortcut_page::ShortcutPagePlugin)
            .add(vmux_team::TeamPlugin)
            .add(vmux_space::SpacePlugin)
            .add(vmux_service::ServicePlugin::default())
            .add(vmux_remote::RemotePlugin::default())
            .add(vmux_start::StartPlugin)
            .add(vmux_browser::BrowserPlugin)
    }
}

#[cfg(feature = "daemon")]
pub struct DaemonAppPlugins;

#[cfg(feature = "daemon")]
impl PluginGroup for DaemonAppPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(VmuxEcsPlugin)
            .add(vmux_job::JobsPlugin)
            .add(ReleaseFlagsPlugin)
            .add(crate::SessionHostRuntimePlugin)
    }
}

#[cfg(feature = "cli")]
pub struct CliAppPlugins;

#[cfg(feature = "cli")]
impl PluginGroup for CliAppPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(VmuxEcsPlugin)
            .add(vmux_job::JobsPlugin)
            .add(crate::VmuxToolPlugin)
    }
}

#[cfg(feature = "mobile")]
pub struct MobileAppPlugins;

#[cfg(feature = "mobile")]
impl PluginGroup for MobileAppPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(vmux_session::SessionPlugin)
            .add(crate::VmuxMobilePlugin)
    }
}

#[cfg(feature = "ecs")]
pub struct VmuxEcsPlugin;

#[cfg(feature = "ecs")]
impl Plugin for VmuxEcsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::ErrorHandlerPlugin::default(),
            vmux_ecs::ScheduleExecutorPlugin::default(),
            TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::ShutdownPlugin,
            vmux_manifest::RegistryPlugin,
        ));
        #[cfg(feature = "store")]
        app.configure_sets(
            Update,
            (
                DocumentStoreSet::Collect,
                DocumentStoreSet::Sync,
                DocumentStoreSet::Dispatch,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                DocumentStoreSet::Collect.in_set(FrameSet::Io),
                DocumentStoreSet::Sync.in_set(FrameSet::Reconcile),
                DocumentStoreSet::Dispatch.in_set(FrameSet::Reconcile),
            ),
        )
        .configure_sets(Last, ShutdownSet::Request.before(AutoSaveSet::Flush));
    }
}
