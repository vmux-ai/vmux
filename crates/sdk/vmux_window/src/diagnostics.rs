use std::io;
use std::path::PathBuf;
use std::sync::Once;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use tracing_subscriber::Layer;
use vmux_profile::ServicePaths;
use vmux_profile::driver::logging::{PanicHook as ProfilePanicHook, RollingLog};

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticsConfig {
    pub log_dir: PathBuf,
    pub log_prefix: String,
    pub max_files: usize,
    pub log_filter: String,
    pub install_panic_hook: bool,
    pub install_log_plugin: bool,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self::for_service(&ServicePaths::current())
    }
}

impl DiagnosticsConfig {
    pub const DEFAULT_LOG_FILTER: &str = "bevy_camera_controller=warn,dioxus_document=off";

    pub fn for_service(paths: &ServicePaths) -> Self {
        Self {
            log_dir: ServicePaths::log_dir(),
            log_prefix: paths.log_prefix(),
            max_files: RollingLog::DEFAULT_MAX_FILES,
            log_filter: Self::DEFAULT_LOG_FILTER.to_string(),
            install_panic_hook: true,
            install_log_plugin: true,
        }
    }

    pub fn with_log_filter(mut self, filter: impl Into<String>) -> Self {
        self.log_filter = filter.into();
        self
    }

    pub fn with_panic_hook(mut self, install: bool) -> Self {
        self.install_panic_hook = install;
        self
    }

    pub fn with_log_plugin(mut self, install: bool) -> Self {
        self.install_log_plugin = install;
        self
    }
}

impl From<&DiagnosticsConfig> for RollingLog {
    fn from(config: &DiagnosticsConfig) -> Self {
        Self::new(config.log_dir.clone(), config.log_prefix.clone()).max_files(config.max_files)
    }
}

impl From<&DiagnosticsConfig> for bevy_log::LogPlugin {
    fn from(config: &DiagnosticsConfig) -> Self {
        Self {
            filter: config.log_filter.clone(),
            custom_layer: |app: &mut App| {
                let config = app
                    .world()
                    .get_resource::<DiagnosticsConfig>()
                    .cloned()
                    .unwrap_or_default();
                let writer = RollingLog::from(&config).non_blocking_writer()?;
                Some(
                    tracing_subscriber::fmt::layer()
                        .with_writer(writer)
                        .with_ansi(false)
                        .boxed(),
                )
            },
            fmt_layer: |_app: &mut App| {
                let (writer, guard) = tracing_appender::non_blocking(io::stderr());
                Box::leak(Box::new(guard));
                Some(tracing_subscriber::fmt::layer().with_writer(writer).boxed())
            },
            ..Self::default()
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct DiagnosticsPlugin {
    config: DiagnosticsConfig,
}

impl DiagnosticsPlugin {
    pub fn new(config: DiagnosticsConfig) -> Self {
        Self { config }
    }

    pub fn install_panic_hook() {
        static INSTALLED: Once = Once::new();
        INSTALLED.call_once(ProfilePanicHook::install_for_service);
    }
}

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config.clone());
        if self.config.install_panic_hook {
            Self::install_panic_hook();
        }
        if self.config.install_log_plugin {
            app.add_plugins(bevy_log::LogPlugin::from(&self.config));
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn plugin_registers_declarative_diagnostics_config_without_log_plugin_when_disabled() {
        let config = DiagnosticsConfig {
            log_dir: PathBuf::from("/tmp/vmux-logs"),
            log_prefix: "vmux-dev-work".into(),
            max_files: 5,
            ..DiagnosticsConfig::default()
        }
        .with_log_filter("vmux_window=debug")
        .with_panic_hook(false)
        .with_log_plugin(false);
        let mut app = App::new();
        app.add_plugins(DiagnosticsPlugin::new(config.clone()));
        app.update();

        assert_eq!(app.world().resource::<DiagnosticsConfig>(), &config);
        assert!(!app.is_plugin_added::<bevy_log::LogPlugin>());
    }

    #[test]
    fn plugin_installs_log_plugin_and_skips_duplicate_log_plugin() {
        let dir = TestTempDir::new("vmux-diagnostics").unwrap();
        let config = DiagnosticsConfig {
            log_dir: dir.path().to_path_buf(),
            log_prefix: "vmux-test".into(),
            ..DiagnosticsConfig::default()
        }
        .with_log_filter("vmux_window=warn")
        .with_panic_hook(false);

        let mut app = App::new();
        app.add_plugins(DiagnosticsPlugin::new(config.clone()));
        app.update();
        assert!(app.is_plugin_added::<bevy_log::LogPlugin>());
        assert_eq!(app.world().resource::<DiagnosticsConfig>(), &config);

        let mut existing_log_app = App::new();
        let without_log_plugin = config.clone().with_log_plugin(false);
        existing_log_app
            .add_plugins(bevy_log::LogPlugin::from(&config))
            .add_plugins(DiagnosticsPlugin::new(without_log_plugin.clone()));
        existing_log_app.update();
        assert!(existing_log_app.is_plugin_added::<bevy_log::LogPlugin>());
        assert_eq!(
            existing_log_app.world().resource::<DiagnosticsConfig>(),
            &without_log_plugin
        );
    }

    #[test]
    fn log_plugin_builder_uses_configured_filter() {
        let default_plugin = bevy_log::LogPlugin::from(&DiagnosticsConfig::default());
        assert_eq!(default_plugin.filter, DiagnosticsConfig::DEFAULT_LOG_FILTER);

        let custom = DiagnosticsConfig::default().with_log_filter("my_app=trace");
        let custom_plugin = bevy_log::LogPlugin::from(&custom);
        assert_eq!(custom_plugin.filter, "my_app=trace");
    }
}
