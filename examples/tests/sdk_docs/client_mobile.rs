use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    App::new()
        .add_plugins((
            MobilePlugins.set(MobilePlugin::titled("Todo Mobile").page_of::<TodoPageView>()),
            TodoPlugin,
        ))
        .run();
}
