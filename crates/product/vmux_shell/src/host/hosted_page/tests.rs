use bevy_app::prelude::*;
use vmux_ecs::PageOpenRequest;
use vmux_ecs::page::PagePlugin;
use vmux_test::TestCorePlugins;

use super::HostedPagePlugin;

pub(super) fn hosted_page_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TestCorePlugins,
        PagePlugin,
        HostedPagePlugin,
    ))
    .add_message::<PageOpenRequest>();
    app
}

mod handoff;
mod routing;
