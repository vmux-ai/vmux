mod counter;
mod view;

use counter::CounterPlugin;
use view::CounterPage;
use vmux_sdk::prelude::*;

pub fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(
                WindowHostConfig::new("Counter")
                    .size(480, 320)
                    .page_of::<CounterPage>(),
            )),
            CounterPlugin,
        ))
        .run();
}
