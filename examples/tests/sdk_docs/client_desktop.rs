use vmux_sdk::prelude::*;

use crate::todo::{TodoPageView, TodoPlugin};

pub fn main() {
    App::new()
        .add_plugins((
            WindowPlugins::new("Todo Desktop", TodoPageView::PAGE).size(480, 320),
            TodoPlugin,
        ))
        .run();
}
