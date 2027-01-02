use bevy_app::prelude::*;
use vmux_ecs::{PageHydration, PageHydrationState};
use vmux_test::TestCorePlugins;

use super::attachment::{Attempt, NativePaths};
use crate::{Session, SimulatorPlugin};

fn simulator_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        vmux_job::JobsPlugin,
        SimulatorPlugin::default(),
    ));
    app.world_mut()
        .spawn(PageHydration::<SimulatorPlugin>::default());
    app
}

#[test]
fn dormant_startup_defers_native_paths_until_first_session() {
    let mut app = simulator_app();
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<SimulatorPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );
    assert_eq!(
        app.world_mut()
            .query::<&NativePaths>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&Attempt>()
            .iter(app.world())
            .count(),
        0
    );

    app.world_mut().spawn(Session::default());
    app.update();
    app.update();

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<SimulatorPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert_eq!(
        app.world_mut()
            .query::<&NativePaths>()
            .iter(app.world())
            .count(),
        1
    );
}
