use bevy_app::{App, Plugin};
use vmux_ecs::UiIpcPlugin;
use vmux_flex::FlexPlugin;

use crate::driver::terminal::TerminalOptions;
use crate::render::TuiRenderPlugin;
use crate::surface::TuiSurfacePlugin;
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
        if !app.is_plugin_added::<FlexPlugin>() {
            app.add_plugins(FlexPlugin);
        }
        if !app.is_plugin_added::<UiIpcPlugin>() {
            app.add_plugins(UiIpcPlugin);
        }
        app.insert_resource(self.config).add_plugins((
            TuiTerminalPlugin,
            TuiSurfacePlugin,
            TuiRenderPlugin,
        ));
    }
}
