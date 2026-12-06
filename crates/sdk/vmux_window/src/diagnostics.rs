use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use bevy_log::BoxedLayer;
use tracing_subscriber::Layer;
use vmux_profile::ServicePaths;
use vmux_profile::driver::logging::RollingLog;

pub use crate::driver::diagnostics::{LogForward, PanicHook};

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

pub struct DiagnosticsSetup<'a>(pub &'a DiagnosticsConfig);

impl DiagnosticsSetup<'_> {
    pub fn rolling_log(&self) -> RollingLog {
        RollingLog::new(self.0.log_dir.clone(), self.0.log_prefix.clone())
            .max_files(self.0.max_files)
    }

    pub fn log_plugin(&self) -> bevy_log::LogPlugin {
        bevy_log::LogPlugin {
            filter: self.0.log_filter.clone(),
            custom_layer: Self::file_layer,
            fmt_layer: LogForward::stderr_layer,
            ..bevy_log::LogPlugin::default()
        }
    }

    pub fn file_layer(app: &mut App) -> Option<BoxedLayer> {
        let config = app
            .world()
            .get_resource::<DiagnosticsConfig>()
            .cloned()
            .unwrap_or_default();
        let writer = DiagnosticsSetup(&config)
            .rolling_log()
            .non_blocking_writer()?;
        Some(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .boxed(),
        )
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
}

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config.clone());
        if self.config.install_panic_hook {
            PanicHook::install();
        }
        if self.config.install_log_plugin && !app.is_plugin_added::<bevy_log::LogPlugin>() {
            app.add_plugins(DiagnosticsSetup(&self.config).log_plugin());
        }
    }
}

#[cfg(test)]
mod tests {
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
        let dir = tempfile::tempdir().unwrap();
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
        existing_log_app
            .add_plugins(DiagnosticsSetup(&config).log_plugin())
            .add_plugins(DiagnosticsPlugin::new(config.clone()));
        existing_log_app.update();
        assert!(existing_log_app.is_plugin_added::<bevy_log::LogPlugin>());
        assert_eq!(
            existing_log_app.world().resource::<DiagnosticsConfig>(),
            &config
        );
    }

    #[test]
    fn log_plugin_builder_uses_configured_filter() {
        let default_plugin = DiagnosticsSetup(&DiagnosticsConfig::default()).log_plugin();
        assert_eq!(default_plugin.filter, DiagnosticsConfig::DEFAULT_LOG_FILTER);

        let custom = DiagnosticsConfig::default().with_log_filter("my_app=trace");
        let custom_plugin = DiagnosticsSetup(&custom).log_plugin();
        assert_eq!(custom_plugin.filter, "my_app=trace");
    }
}
