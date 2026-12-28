#[cfg(feature = "window")]
use crate::desktop::{DesktopConfig, DesktopPlugin};
#[cfg(any(
    feature = "ecs",
    feature = "window",
    feature = "mobile",
    feature = "http-server",
    feature = "quic-server"
))]
use bevy_app::{PluginGroup, PluginGroupBuilder};
#[cfg(feature = "window")]
use vmux_ecs::FilePath;
#[cfg(feature = "window")]
use vmux_page::{Page, PageAppearance};
#[cfg(feature = "quic-server")]
use vmux_transport::quic::server::QuicServerPlugin;
#[cfg(all(feature = "quic-server", not(feature = "http-server")))]
use vmux_transport::quic::server::TokioRuntimePlugin;
#[cfg(all(feature = "window", feature = "menu"))]
use vmux_window::menu::MenuPlugin;

#[cfg(feature = "ecs")]
pub struct MinimalPlugins;

#[cfg(feature = "ecs")]
impl PluginGroup for MinimalPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>()
            .add(vmux_ecs::ErrorHandlerPlugin::default())
            .add(vmux_ecs::ScheduleExecutorPlugin::default())
            .add(vmux_ecs::time::TimePlugin)
            .add(vmux_ecs::PrimitivesPlugin)
            .add(vmux_ecs::OperationPlugin)
            .add(vmux_ecs::ShutdownPlugin);
        #[cfg(feature = "store")]
        let builder = builder.add(crate::store_schedule::StoreSchedulePlugin);
        builder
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
            .add_group(MinimalPlugins)
            .add(vmux_ecs::UiIpcPlugin)
            .add(vmux_flex::FlexPlugin);
        #[cfg(feature = "menu")]
        let builder = builder.add(MenuPlugin);
        builder.add(DesktopPlugin::default())
    }
}

#[cfg(feature = "window")]
#[derive(Default)]
pub struct WindowPlugins {
    config: DesktopConfig,
}

#[cfg(feature = "window")]
impl WindowPlugins {
    pub fn new(title: impl Into<String>, page: &'static Page) -> Self {
        Self {
            config: DesktopConfig::new(title).page(page),
        }
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            config: DesktopConfig::new(title),
        }
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.config = self.config.size(width, height);
        self
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.config = self.config.page(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config = self.config.appearance(appearance);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.config = self.config.asset_directory(directory);
        self
    }

    pub fn headless(mut self) -> Self {
        self.config = self.config.headless();
        self
    }
}

#[cfg(feature = "window")]
impl From<DesktopConfig> for WindowPlugins {
    fn from(config: DesktopConfig) -> Self {
        Self { config }
    }
}

#[cfg(feature = "window")]
impl PluginGroup for WindowPlugins {
    fn build(self) -> PluginGroupBuilder {
        DefaultPlugins.set(DesktopPlugin::new(self.config))
    }
}

#[cfg(feature = "mobile")]
pub struct MobilePlugins;

#[cfg(feature = "mobile")]
impl PluginGroup for MobilePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add_group(MinimalPlugins)
            .add(vmux_ecs::UiIpcPlugin)
            .add(vmux_page::MobilePlugin::default())
    }
}

#[cfg(any(feature = "http-server", feature = "quic-server"))]
pub struct ServerPlugins;

#[cfg(any(feature = "http-server", feature = "quic-server"))]
impl PluginGroup for ServerPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>().add_group(MinimalPlugins);
        #[cfg(feature = "http-server")]
        let builder = builder
            .add(vmux_http::TokioRuntimePlugin::default())
            .add(vmux_http::HttpServerPlugin);
        #[cfg(all(feature = "quic-server", not(feature = "http-server")))]
        let builder = builder.add(TokioRuntimePlugin::default());
        #[cfg(feature = "quic-server")]
        let builder = builder.add(QuicServerPlugin);
        #[cfg(feature = "runner")]
        let builder = builder.add(vmux_runner::HeadlessRunnerPlugin::default());
        builder
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "window")]
    use crate::desktop::{DesktopConfig, DesktopPlugin};
    #[cfg(feature = "ecs")]
    use bevy_app::{App, PluginGroup};
    #[cfg(feature = "window")]
    use vmux_page::PageHostConfig;
    #[cfg(feature = "window")]
    use vmux_window::WindowHostConfig;

    #[cfg(feature = "ecs")]
    use super::MinimalPlugins;
    #[cfg(any(feature = "http-server", feature = "quic-server"))]
    use super::ServerPlugins;
    #[cfg(feature = "window")]
    use super::{DefaultPlugins, WindowPlugins};

    #[cfg(feature = "ecs")]
    #[test]
    fn minimal_plugins_bootstrap_core_ecs() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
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
        app.add_plugins(DefaultPlugins.set(DesktopPlugin::headless("SDK Test")));
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<vmux_flex::FlexPlugin>());
        assert!(app.is_plugin_added::<DesktopPlugin>());
        #[cfg(feature = "window-diagnostics")]
        assert!(app.is_plugin_added::<vmux_window::DiagnosticsPlugin>());
        assert_eq!(
            app.world_mut()
                .query::<&WindowHostConfig>()
                .single(app.world())
                .expect("single WindowHostConfig")
                .title,
            "SDK Test"
        );

        let mut trimmed = App::new();
        trimmed.add_plugins(
            DefaultPlugins
                .set(DesktopPlugin::headless("SDK Trimmed"))
                .disable::<vmux_ecs::OperationPlugin>(),
        );
        trimmed.update();
        assert!(trimmed.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(!trimmed.is_plugin_added::<vmux_ecs::OperationPlugin>());
    }

    #[cfg(feature = "window")]
    #[test]
    fn window_plugins_bootstrap_desktop_config_with_builder_sugar() {
        let mut app = App::new();
        app.add_plugins(
            WindowPlugins::titled("Window Sugar")
                .size(640, 480)
                .stylesheet("body { color: white; }")
                .headless(),
        );
        app.update();
        assert!(app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>());
        assert!(app.is_plugin_added::<DesktopPlugin>());
        let window_config = app
            .world_mut()
            .query::<&WindowHostConfig>()
            .single(app.world())
            .expect("single WindowHostConfig")
            .clone();
        let page_config = app
            .world_mut()
            .query::<&PageHostConfig>()
            .single(app.world())
            .expect("single PageHostConfig")
            .clone();
        assert_eq!(window_config.title, "Window Sugar");
        assert_eq!((window_config.width, window_config.height), (640, 480));
        assert_eq!(
            page_config.stylesheet.as_deref(),
            Some("body { color: white; }")
        );
        assert!(window_config.headless);

        let mut from_config = App::new();
        from_config.add_plugins(
            WindowPlugins::from(DesktopConfig::new("From Config").headless())
                .build()
                .disable::<vmux_ecs::OperationPlugin>(),
        );
        from_config.update();
        assert_eq!(
            from_config
                .world_mut()
                .query::<&WindowHostConfig>()
                .single(from_config.world())
                .expect("single WindowHostConfig")
                .title,
            "From Config"
        );
        assert!(!from_config.is_plugin_added::<vmux_ecs::OperationPlugin>());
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
                .set(DesktopPlugin::headless("SDK Diagnostics"))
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
                .set(DesktopPlugin::headless("SDK No Diagnostics"))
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
        assert!(app.is_plugin_added::<super::QuicServerPlugin>());
    }
}
