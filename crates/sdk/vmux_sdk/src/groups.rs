#[cfg(any(
    feature = "ecs",
    feature = "window",
    feature = "mobile",
    feature = "http-server",
    feature = "quic-server"
))]
use bevy_app::{PluginGroup, PluginGroupBuilder};

#[cfg(feature = "ecs")]
pub struct MinimalPlugins;

#[cfg(feature = "ecs")]
impl PluginGroup for MinimalPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(vmux_ecs::ScheduleExecutorPlugin::default())
            .add(vmux_ecs::time::TimePlugin)
            .add(vmux_ecs::PrimitivesPlugin)
            .add(vmux_ecs::OperationPlugin)
            .add(vmux_ecs::ShutdownPlugin)
    }
}

#[cfg(feature = "window")]
pub struct DefaultPlugins;

#[cfg(feature = "window")]
impl PluginGroup for DefaultPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>();
        #[cfg(feature = "window-diagnostics")]
        let builder = builder.add(vmux_window::DiagnosticsPlugin::default());
        let builder = builder
            .add(vmux_ecs::ScheduleExecutorPlugin::default())
            .add(vmux_ecs::time::TimePlugin)
            .add(vmux_ecs::PrimitivesPlugin)
            .add(vmux_ecs::OperationPlugin)
            .add(vmux_ecs::ShutdownPlugin)
            .add(vmux_flex::FlexPlugin);
        #[cfg(feature = "menu")]
        let builder = builder.add(vmux_menu::MenuPlugin);
        builder.add(vmux_window::WindowHostPlugin::default())
    }
}

#[cfg(feature = "mobile")]
pub struct MobilePlugins;

#[cfg(feature = "mobile")]
impl PluginGroup for MobilePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(vmux_ecs::ScheduleExecutorPlugin::default())
            .add(vmux_ecs::time::TimePlugin)
            .add(vmux_ecs::PrimitivesPlugin)
            .add(vmux_ecs::OperationPlugin)
            .add(vmux_ecs::ShutdownPlugin)
            .add(vmux_window::MobileHostPlugin::default())
    }
}

#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub struct ServerPlugins;

#[cfg(any(feature = "http-server", feature = "quic-server"))]
impl PluginGroup for ServerPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>()
            .add(vmux_ecs::ScheduleExecutorPlugin::default())
            .add(vmux_ecs::time::TimePlugin)
            .add(vmux_ecs::PrimitivesPlugin)
            .add(vmux_ecs::OperationPlugin)
            .add(vmux_ecs::ShutdownPlugin);
        #[cfg(feature = "http-server")]
        let builder = builder
            .add(vmux_http::TokioRuntimePlugin::default())
            .add(vmux_http::HttpServerPlugin);
        #[cfg(all(feature = "quic-server", not(feature = "http-server")))]
        let builder = builder.add(vmux_quic::TokioRuntimePlugin::default());
        #[cfg(feature = "quic-server")]
        let builder = builder.add(vmux_quic::QuicServerPlugin);
        #[cfg(feature = "runner")]
        let builder = builder.add(vmux_runner::HeadlessRunnerPlugin::default());
        builder
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "ecs")]
    use bevy_app::{App, PluginGroup};
    #[cfg(feature = "window")]
    use vmux_window::{WindowHostConfig, WindowHostPlugin};

    #[cfg(feature = "window")]
    use super::DefaultPlugins;
    #[cfg(feature = "ecs")]
    use super::MinimalPlugins;
    #[cfg(any(feature = "http-server", feature = "quic-server"))]
    use super::ServerPlugins;

    #[cfg(feature = "ecs")]
    #[test]
    fn minimal_plugins_bootstrap_core_ecs() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::time::TimePlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::OperationPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ShutdownPlugin>());
    }

    #[cfg(feature = "ecs")]
    #[test]
    fn minimal_plugins_support_opting_out_of_single_threaded_executor() {
        let mut disabled = App::new();
        disabled.add_plugins(
            MinimalPlugins
                .build()
                .disable::<vmux_ecs::ScheduleExecutorPlugin>(),
        );
        disabled.update();
        assert!(!disabled.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());

        let mut overridden = App::new();
        overridden
            .add_plugins(MinimalPlugins.set(vmux_ecs::ScheduleExecutorPlugin::multi_threaded()));
        overridden.update();
        assert!(overridden.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());
    }

    #[cfg(feature = "window")]
    #[test]
    fn default_plugins_support_headless_window_override() {
        let mut app = App::new();
        app.add_plugins(DefaultPlugins.set(WindowHostPlugin::headless("SDK Test")));
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_flex::FlexPlugin>());
        assert!(app.is_plugin_added::<WindowHostPlugin>());
        #[cfg(feature = "window-diagnostics")]
        assert!(app.is_plugin_added::<vmux_window::DiagnosticsPlugin>());
        assert_eq!(app.world().resource::<WindowHostConfig>().title, "SDK Test");
    }

    #[cfg(feature = "window-diagnostics")]
    #[test]
    fn default_plugins_support_diagnostics_override_and_disable() {
        let config = vmux_window::DiagnosticsConfig::default()
            .with_log_filter("sdk_test=debug")
            .with_panic_hook(false)
            .with_log_plugin(false);
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowHostPlugin::headless("SDK Diagnostics"))
                .set(vmux_window::DiagnosticsPlugin::new(config.clone())),
        );
        app.update();
        assert!(app.is_plugin_added::<vmux_window::DiagnosticsPlugin>());
        assert_eq!(
            app.world().resource::<vmux_window::DiagnosticsConfig>(),
            &config
        );

        let mut disabled = App::new();
        disabled.add_plugins(
            DefaultPlugins
                .set(WindowHostPlugin::headless("SDK No Diagnostics"))
                .disable::<vmux_window::DiagnosticsPlugin>(),
        );
        disabled.update();
        assert!(!disabled.is_plugin_added::<vmux_window::DiagnosticsPlugin>());
    }

    #[cfg(any(feature = "http-server", feature = "quic-server"))]
    #[test]
    fn server_plugins_bootstrap_network_servers() {
        let mut app = App::new();
        app.add_plugins(ServerPlugins);
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ShutdownPlugin>());
        #[cfg(feature = "http-server")]
        assert!(app.is_plugin_added::<vmux_http::HttpServerPlugin>());
        #[cfg(feature = "quic-server")]
        assert!(app.is_plugin_added::<vmux_quic::QuicServerPlugin>());
    }
}
