#[cfg(all(feature = "runtime", not(target_os = "ios")))]
pub use crate::runtime::VmuxRuntimePlugin;
#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin};
use vmux_macro::app_plugin;

#[cfg(test)]
mod tests;

#[app_plugin]
pub enum VmuxPlugin {
    #[plugin(feature = "ecs", desktop, daemon, cli, mcp)]
    Ecs(VmuxEcsPlugin),
    #[plugin(feature = "jobs", desktop, daemon, cli, mcp, requires(ecs))]
    Jobs(vmux_job::JobsPlugin),
    #[plugin(feature = "account", desktop, requires(ecs))]
    Account(vmux_account::AccountPlugin),
    #[plugin(feature = "account-local", desktop, requires(account, jobs))]
    AccountLocal(vmux_account::local::LocalPlugin),
    #[plugin(feature = "release-flags", desktop, daemon, requires(ecs, jobs))]
    ReleaseFlags(vmux_account::flags::ReleaseFlagsPlugin),
    #[plugin(
        feature = "account-cloud",
        desktop,
        requires(account_local, release_flags)
    )]
    AccountCloud(vmux_account::cloud::AccountCloudPlugin),
    #[plugin(feature = "profile-account", desktop, requires(account_local, runtime))]
    ProfileAccount(vmux_account::ProfileBindingPlugin),
    #[plugin(feature = "cli", cli, mcp, requires(ecs, jobs))]
    CliTools(crate::VmuxToolPlugin),
    #[plugin(feature = "daemon", daemon, requires(ecs, jobs, release_flags))]
    ServiceDaemon(crate::SessionHostRuntimePlugin),
    #[plugin(feature = "project", desktop, requires(ecs))]
    Project(vmux_project::ProjectPlugin),
    #[plugin(feature = "extension-core", desktop, requires(ecs, jobs))]
    ExtensionCore(vmux_extension::ExtensionPlugin),
    #[plugin(feature = "lsp", requires(ecs))]
    Lsp(vmux_lsp::LspPlugin),
    #[plugin(feature = "flex", desktop, requires(ecs))]
    Flex(vmux_flex::FlexPlugin),
    #[plugin(feature = "menu", desktop, requires(ecs))]
    Menu(vmux_menu::MenuPlugin),
    #[plugin(feature = "menu-native", desktop, requires(menu))]
    MenuNative(vmux_menu::NativeMenuPlugin),
    #[plugin(feature = "runtime", desktop, requires(ecs, flex, jobs))]
    Runtime(VmuxRuntimePlugin),
    #[plugin(
        feature = "feature-flags",
        desktop,
        requires(runtime, jobs, release_flags)
    )]
    FeatureFlags(vmux_account::flags::FeatureFlagsPlugin),
    #[plugin(feature = "command", desktop, requires(runtime))]
    Command(vmux_command::CommandPlugin),
    #[plugin(feature = "setting", desktop, requires(runtime))]
    Setting(vmux_setting::SettingsPlugin),
    #[plugin(feature = "session", desktop, mobile)]
    Session(vmux_session::SessionClientPlugin),
    #[plugin(feature = "layout", desktop, requires(ecs))]
    Layout(vmux_layout::LayoutPlugin),
    #[plugin(
        feature = "layout-runtime",
        desktop,
        requires(layout, command, setting)
    )]
    LayoutRuntime(vmux_layout::LayoutRuntimePlugin),
    #[plugin(feature = "tool", desktop, requires(layout_runtime))]
    Tool(vmux_mcp::McpToolsPlugin),
    #[plugin(feature = "bookmark", desktop, requires(layout_runtime))]
    Bookmark(vmux_bookmark::BookmarkPlugin),
    #[plugin(feature = "capture", desktop, requires(tool))]
    Input(vmux_input::InputPlugin),
    #[plugin(feature = "vault", desktop, requires(layout_runtime))]
    Vault(vmux_vault::VaultPlugin),
    #[plugin(feature = "workflow", desktop, requires(layout_runtime))]
    Workflow(vmux_workflow::WorkflowPagePlugin),
    #[plugin(feature = "tasks", desktop, requires(layout_runtime, session))]
    Tasks(vmux_tasks::TasksPagePlugin),
    #[plugin(feature = "annotation", desktop, requires(layout_runtime, tool))]
    Annotation(vmux_annotation::AnnotationPlugin),
    #[plugin(feature = "terminal", desktop, requires(layout_runtime, service))]
    Terminal(vmux_terminal::TerminalPlugin),
    #[plugin(feature = "knowledge", desktop, requires(runtime))]
    Knowledge(vmux_knowledge::KnowledgePlugin),
    #[plugin(
        feature = "editor",
        desktop,
        requires(layout_runtime, project, lsp, knowledge, tool)
    )]
    Editor(vmux_editor::EditorPlugin),
    #[plugin(feature = "extension", desktop, requires(browser, extension_core))]
    Extension(vmux_extension::ExtensionHostPlugin),
    #[plugin(feature = "git", desktop, requires(layout_runtime))]
    Git(vmux_git::GitPlugin),
    #[plugin(feature = "gallery", desktop, requires(layout_runtime))]
    Gallery(vmux_gallery::GalleryPlugin),
    #[plugin(feature = "inspect", desktop, requires(ecs))]
    Inspect(crate::inspect_probe::VmuxInspectPlugin),
    #[plugin(
        feature = "inspector",
        desktop,
        requires(layout_runtime, jobs, tool, inspect)
    )]
    Inspector(vmux_inspector::InspectorPlugin),
    #[plugin(
        feature = "acp",
        desktop,
        requires(command, editor, history, knowledge, service, session, space, terminal)
    )]
    Acp(vmux_acp::AcpPlugin),
    #[plugin(feature = "history", desktop, requires(runtime))]
    History(vmux_history::HistoryPlugin),
    #[plugin(feature = "container", desktop, requires(layout_runtime))]
    Container(vmux_container::ContainerPlugin),
    #[plugin(feature = "simulator", desktop, requires(layout_runtime))]
    Simulator(vmux_simulator::SimulatorPlugin),
    #[plugin(feature = "shortcut", desktop, requires(runtime))]
    Shortcut(vmux_shortcut::ShortcutPlugin),
    #[plugin(feature = "team", desktop, requires(runtime, profile_account))]
    Team(vmux_team::TeamPlugin),
    #[plugin(feature = "space", desktop, requires(layout_runtime))]
    Space(vmux_space::SpacePlugin),
    #[plugin(feature = "service", desktop, requires(runtime))]
    Service(vmux_service::plugin::ServicePlugin),
    #[plugin(feature = "remote", desktop, requires(layout_runtime, service))]
    Remote(vmux_remote::RemotePlugin),
    #[plugin(feature = "start", desktop, requires(runtime))]
    Start(vmux_start::StartPlugin),
    #[plugin(feature = "browser", desktop, requires(layout_runtime))]
    Browser(vmux_browser::BrowserPlugin),
    #[plugin(feature = "mobile", mobile)]
    MobilePages(crate::VmuxMobilePlugin),
}

#[cfg(feature = "ecs")]
pub struct VmuxEcsPlugin;

#[cfg(feature = "ecs")]
impl Plugin for VmuxEcsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::ScheduleExecutorPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::OperationPlugin,
            vmux_ecs::ShutdownPlugin,
            vmux_feature::RegistryPlugin,
        ));
    }
}
