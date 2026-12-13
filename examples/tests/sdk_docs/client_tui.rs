use vmux_sdk::prelude::*;
use vmux_tui::prelude::{TuiFrameworkPlugin, TuiHostConfig};

use crate::todo::TodoPlugin;

pub fn main() {
    let config = TuiHostConfig::new("Todo TUI").size(80, 18);
    App::new()
        .add_plugins((
            MinimalPlugins,
            FlexPlugin,
            TuiFrameworkPlugin::new(config),
            TodoPlugin,
        ))
        .run();
}
