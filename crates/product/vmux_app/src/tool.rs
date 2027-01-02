use bevy_app::{App, Plugin};
use vmux_contract::knowledge::KnowledgeToolPlugin;
use vmux_contract::vault::VaultToolPlugin;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_session::host::ChatToolPlugin;
use vmux_shell::tool::LayoutToolPlugin;

pub struct VmuxToolPlugin;

impl Plugin for VmuxToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::plugin::Feature::MANIFEST),
            vmux_container::ContainerPlugin {
                host: false,
                cli: true,
            },
            vmux_service::ServicePlugin {
                client: false,
                cli: true,
                ..Default::default()
            },
            vmux_mcp::ToolCliPlugin,
            vmux_mcp::ConnectorToolPlugin,
            vmux_mcp::McpCliPlugin,
            vmux_annotation::AnnotationToolPlugin,
            ManifestPlugin::new(crate::plugin::Feature::MANIFEST),
        ))
        .add_plugins((
            vmux_shell::CommandToolPlugin,
            vmux_team::TeamToolPlugin,
            vmux_browser::BrowserToolPlugin,
            vmux_extension::ExtensionToolPlugin,
            ChatToolPlugin,
            vmux_editor::FileToolPlugin,
            KnowledgeToolPlugin,
            VaultToolPlugin,
            LayoutToolPlugin,
            vmux_bookmark::BookmarkToolPlugin,
            vmux_agent::SettingToolPlugin,
            vmux_account::FlagToolPlugin,
            vmux_space::SpaceToolPlugin,
            vmux_terminal::TerminalToolPlugin,
            vmux_simulator::SimulatorPlugin {
                runtime: false,
                tools: true,
                stream_origin: None,
            },
        ));
    }
}
