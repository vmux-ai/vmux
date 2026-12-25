use bevy_app::{App, Plugin};
use vmux_ecs::{ErrorHandlerPlugin, ScheduleExecutorPlugin, UiIpcPlugin};
use vmux_flex::FlexPlugin;

use crate::encoder::AnsiRenderPlugin;
use crate::render::VirtualDomGridPlugin;
use crate::terminal::TerminalOptions;
use crate::terminal_plugin::{TerminalSurfacePlugin, TuiConfig};
use crate::theme::{Palette, TuiPalette};

pub struct TuiDomPlugin {
    config: TuiConfig,
    palette: Palette,
}

pub type TuiPlugin = TuiDomPlugin;

impl Default for TuiDomPlugin {
    fn default() -> Self {
        Self::interactive(TerminalOptions::default())
    }
}

impl TuiDomPlugin {
    pub fn interactive(options: TerminalOptions) -> Self {
        Self {
            config: TuiConfig {
                headless_size: None,
                options,
            },
            palette: Palette::default(),
        }
    }

    pub fn headless(cols: u16, rows: u16) -> Self {
        Self {
            config: TuiConfig {
                headless_size: Some((cols, rows)),
                options: TerminalOptions::default(),
            },
            palette: Palette::default(),
        }
    }

    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = palette;
        self
    }
}

impl Plugin for TuiDomPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config)
            .insert_resource(TuiPalette(self.palette))
            .add_plugins((
                ErrorHandlerPlugin::default(),
                ScheduleExecutorPlugin::default(),
                FlexPlugin,
                UiIpcPlugin,
                TerminalSurfacePlugin,
                VirtualDomGridPlugin,
                AnsiRenderPlugin,
            ));
    }
}
