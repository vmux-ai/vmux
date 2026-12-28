use vmux_flex::FlexPlugin;
use vmux_sdk::prelude::*;
use vmux_tui::prelude::TuiHostPlugin;

use crate::todo::TodoPlugin;

pub fn main() {
    App::new()
        .add_plugins((
            MinimalPlugins,
            FlexPlugin,
            TuiHostPlugin::titled("Todo TUI").size(80, 18),
            TodoPlugin,
        ))
        .run();
}
