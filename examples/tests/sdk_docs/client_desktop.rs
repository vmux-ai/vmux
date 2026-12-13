use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(
                DesktopPlugin::titled("Todo Desktop")
                    .size(480, 320)
                    .page_of::<TodoPageView>(),
            ),
            TodoPlugin,
        ))
        .run();
}
