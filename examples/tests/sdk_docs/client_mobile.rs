use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    let config = MobileHostConfig::new("Todo Mobile").page_of::<TodoPageView>();
    App::new()
        .add_plugins((MobilePlugins.set(MobileHostPlugin::new(config)), TodoPlugin))
        .run();
}
