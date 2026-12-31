use bevy_app::prelude::*;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{PageHydration, PageHydrationState, PageMetadata};
use vmux_test::TestCorePlugins;

use super::attachment::{Attempt, NativePaths};
use super::input::SimulatorNativeKey;
use crate::SimulatorPlugin;

fn simulator_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        vmux_job::JobsPlugin,
        vmux_manifest::RegistryPlugin,
        SimulatorPlugin,
    ));
    app
}

#[test]
fn dormant_startup_defers_native_paths_and_key_bindings_until_first_open() {
    let mut app = simulator_app();
    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: "vmux://start/".into(),
            title: "Start".into(),
            ..Default::default()
        },
    ));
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
            .query::<&SimulatorNativeKey>()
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

    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: SimulatorPlugin::url().into(),
            title: "Simulator".into(),
            ..Default::default()
        },
    ));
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
    assert!(
        app.world_mut()
            .query::<&SimulatorNativeKey>()
            .iter(app.world())
            .count()
            > 0
    );
}
