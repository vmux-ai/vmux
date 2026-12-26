mod counter;
mod view;

use counter::CounterPlugin;
use view::CounterPage;
use vmux_sdk::prelude::*;

pub fn main() {
    App::new()
        .add_plugins((
            WindowPlugins::new("Counter", CounterPage::PAGE).size(480, 320),
            CounterPlugin,
        ))
        .run();
}
