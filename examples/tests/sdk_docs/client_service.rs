use vmux_sdk::prelude::*;

use crate::todo::TodoPlugin;

pub fn main() {
    App::new()
        .add_plugins((ServerPlugins.set(RunnerPlugin::default()), TodoPlugin))
        .run();
}
