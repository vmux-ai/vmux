use std::path::PathBuf;

use bevy_app::{App, Plugin, Startup};
use bevy_ecs::prelude::{Res, Resource};
use vmux_profile::ServicePaths;
use vmux_profile::driver::logging::RollingLog;

pub use crate::driver::diagnostics::{LogForward, PanicHook};

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticsConfig {
    pub log_dir: PathBuf,
    pub log_prefix: String,
    pub max_files: usize,
    pub install_panic_hook: bool,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self::for_service(&ServicePaths::current())
    }
}

impl DiagnosticsConfig {
    pub fn for_service(paths: &ServicePaths) -> Self {
        Self {
            log_dir: ServicePaths::log_dir(),
            log_prefix: paths.log_prefix(),
            max_files: RollingLog::DEFAULT_MAX_FILES,
            install_panic_hook: true,
        }
    }

    pub fn rolling_log(&self) -> RollingLog {
        RollingLog::new(self.log_dir.clone(), self.log_prefix.clone()).max_files(self.max_files)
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
        app.insert_resource(self.config.clone())
            .add_systems(Startup, install_panic_hook);
    }
}

fn install_panic_hook(config: Res<DiagnosticsConfig>) {
    if config.install_panic_hook {
        PanicHook::install();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_registers_declarative_diagnostics_config() {
        let config = DiagnosticsConfig {
            log_dir: PathBuf::from("/tmp/vmux-logs"),
            log_prefix: "vmux-dev-work".into(),
            max_files: 5,
            install_panic_hook: false,
        };
        let mut app = App::new();
        app.add_plugins(DiagnosticsPlugin::new(config.clone()));
        app.update();

        assert_eq!(app.world().resource::<DiagnosticsConfig>(), &config);
    }
}
