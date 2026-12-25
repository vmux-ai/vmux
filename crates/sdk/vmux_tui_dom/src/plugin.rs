use bevy_app::{App, Plugin};
use vmux_ecs::{ErrorHandlerPlugin, ScheduleExecutorPlugin, UiIpcPlugin};
use vmux_flex::FlexPlugin;

use crate::render::TuiRenderPlugin;
use crate::storage::file::{ProcessTuiDomEnv, TuiDomEnvConfig};
use crate::surface::TuiSurfacePlugin;
use crate::terminal::TerminalOptions;
use crate::terminal_plugin::{TuiConfig, TuiTerminalPlugin};

pub struct TuiPlugin {
    config: TuiConfig,
}

impl Default for TuiPlugin {
    fn default() -> Self {
        Self::interactive(TerminalOptions::default())
    }
}

impl TuiPlugin {
    pub fn interactive(options: TerminalOptions) -> Self {
        Self {
            config: TuiConfig {
                headless_size: None,
                options,
            },
        }
    }

    pub fn headless(cols: u16, rows: u16) -> Self {
        Self {
            config: TuiConfig {
                headless_size: Some((cols, rows)),
                options: TerminalOptions::default(),
            },
        }
    }
}

impl Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| TuiDomEnvConfig::from(ProcessTuiDomEnv));
        app.insert_resource(self.config).add_plugins((
            ErrorHandlerPlugin::default(),
            ScheduleExecutorPlugin::default(),
            FlexPlugin,
            UiIpcPlugin,
            TuiTerminalPlugin,
            TuiSurfacePlugin,
            TuiRenderPlugin,
        ));
    }
}
