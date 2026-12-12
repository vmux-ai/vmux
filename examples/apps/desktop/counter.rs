use vmux_examples::counter::{COUNTER_PAGE, CounterPlugin};
use vmux_sdk::prelude::*;

fn main() {
    let mut config = WindowHostConfig::new("Vmux Counter")
        .size(480, 320)
        .page(&COUNTER_PAGE)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            CounterPlugin,
        ))
        .run();
}
