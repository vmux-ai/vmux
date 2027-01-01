use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    App::new()
        .add_plugins((
            MobilePlugins.set(MobilePagePlugin::from(MobileConfig {
                title: "Todo Mobile".into(),
                startup_page: Some(TodoPageView::PAGE),
                ..Default::default()
            })),
            TodoPlugin,
        ))
        .run();
}
