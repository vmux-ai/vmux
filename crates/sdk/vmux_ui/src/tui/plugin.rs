use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Name;
use vmux_ecs::{ErrorHandlerPlugin, ScheduleExecutorPlugin, UiIpcPlugin};
use vmux_flex::FlexPlugin;

use crate::tui::encoder::AnsiRenderPlugin;
use crate::tui::focus::TuiFocusPlugin;
use crate::tui::render::VirtualDomGridPlugin;
use crate::tui::style::ColorProfile;
use crate::tui::terminal::TerminalOptions;
use crate::tui::terminal_plugin::{TerminalSurfacePlugin, TuiConfig};
use crate::tui::theme::{Palette, TuiPalette};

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
                options: TerminalOptions {
                    color_profile: ColorProfile::TrueColor,
                    ..TerminalOptions::default()
                },
            },
            palette: Palette::default(),
        }
    }

    pub fn with_color_profile(mut self, color_profile: ColorProfile) -> Self {
        self.config.options.color_profile = color_profile;
        self
    }

    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = palette;
        self
    }
}

impl Plugin for TuiDomPlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if let Ok(mut existing) = world.query::<&mut TuiConfig>().single_mut(world) {
            *existing = self.config;
        } else {
            world.spawn((Name::new("TuiConfig"), self.config));
        }
        if let Ok(mut existing) = world.query::<&mut TuiPalette>().single_mut(world) {
            *existing = TuiPalette(self.palette);
        } else {
            world.spawn((Name::new("TuiPalette"), TuiPalette(self.palette)));
        }
        app.add_plugins((
            ErrorHandlerPlugin::default(),
            ScheduleExecutorPlugin::default(),
            FlexPlugin,
            UiIpcPlugin,
            TerminalSurfacePlugin,
            TuiFocusPlugin,
            VirtualDomGridPlugin,
            AnsiRenderPlugin,
        ));
    }
}
