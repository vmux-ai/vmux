use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    let config = WindowHostConfig::new("Todo Desktop")
        .size(480, 320)
        .page_of::<TodoPageView>();
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            TodoPlugin,
        ))
        .run();
}
