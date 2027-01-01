use vmux_examples::counter::{COUNTER_PAGE, CounterPlugin};
use vmux_sdk::prelude::*;

fn main() {
    let mut config = MobileConfig {
        title: "Vmux Counter".into(),
        startup_page: Some(&COUNTER_PAGE),
        stylesheet: Some(vmux_examples::STYLESHEET.into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            MobilePlugins.set(MobilePagePlugin::from(config)),
            CounterPlugin,
        ))
        .run();
}
