use vmux_examples::counter::{COUNTER_PAGE, CounterPlugin};
use vmux_sdk::prelude::*;

fn main() {
    let mut window = WindowPlugins::new("Vmux Counter", &COUNTER_PAGE)
        .size(480, 320)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        window = window.headless();
    }
    App::new().add_plugins((window, CounterPlugin)).run();
}
