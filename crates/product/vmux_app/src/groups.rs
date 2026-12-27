#[cfg(feature = "window")]
pub use vmux_sdk::DefaultPlugins;
#[cfg(feature = "ecs")]
pub use vmux_sdk::MinimalPlugins;
#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub use vmux_sdk::ServerPlugins;

#[cfg(test)]
mod tests {
    #[cfg(feature = "ecs")]
    use bevy_app::App;
    #[cfg(any(feature = "ecs", feature = "window"))]
    use bevy_app::PluginGroup;
    #[cfg(feature = "window")]
    use vmux_sdk::DesktopPlugin;
    #[cfg(feature = "quic-server")]
    use vmux_transport::quic::server::QuicServerPlugin;
    #[cfg(feature = "window")]
    use vmux_window::WindowHostConfig;

    #[cfg(feature = "window")]
    use super::DefaultPlugins;
    #[cfg(feature = "ecs")]
    use super::MinimalPlugins;
    #[cfg(any(feature = "http-server", feature = "quic-server"))]
    use super::ServerPlugins;

    #[cfg(feature = "ecs")]
    #[test]
    fn minimal_plugins_reexport_sdk_group_with_executor_and_disable() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::time::TimePlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::OperationPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ShutdownPlugin>());

        let mut trimmed = App::new();
        trimmed.add_plugins(
            MinimalPlugins
                .build()
                .disable::<vmux_ecs::OperationPlugin>(),
        );
        trimmed.update();
        assert!(trimmed.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(trimmed.is_plugin_added::<vmux_ecs::time::TimePlugin>());
        assert!(!trimmed.is_plugin_added::<vmux_ecs::OperationPlugin>());
    }

    #[cfg(feature = "window")]
    #[test]
    fn default_plugins_reexport_sdk_group_with_override_and_disable() {
        let mut app = App::new();
        app.add_plugins(DefaultPlugins.set(DesktopPlugin::headless("Bootstrap Test")));
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_flex::FlexPlugin>());
        assert!(app.is_plugin_added::<DesktopPlugin>());
        let config = app
            .world_mut()
            .query::<&WindowHostConfig>()
            .single(app.world())
            .expect("single WindowHostConfig")
            .clone();
        assert_eq!(config.title, "Bootstrap Test");
        assert!(config.headless);

        let mut no_window = App::new();
        no_window.add_plugins(DefaultPlugins.build().disable::<DesktopPlugin>());
        no_window.update();
        assert!(no_window.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(!no_window.is_plugin_added::<DesktopPlugin>());
    }

    #[cfg(any(feature = "http-server", feature = "quic-server"))]
    #[test]
    fn server_plugins_reexport_sdk_group_with_network_servers_and_shutdown() {
        let mut app = App::new();
        app.add_plugins(ServerPlugins);
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ShutdownPlugin>());
        #[cfg(feature = "http-server")]
        assert!(app.is_plugin_added::<vmux_http::HttpServerPlugin>());
        #[cfg(feature = "quic-server")]
        assert!(app.is_plugin_added::<QuicServerPlugin>());
    }
}
