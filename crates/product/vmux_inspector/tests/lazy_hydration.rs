#![cfg(feature = "host")]

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use vmux_ecs::{Operation, PageHydration, PageHydrationState, PageMetadata};
use vmux_inspect::{InspectProbePlugin, Watchers};
use vmux_inspector::{InspectorPlugin, Session};
use vmux_job::JobsPlugin;
use vmux_manifest::RegistryPlugin;
use vmux_test::TestCorePlugins;
use vmux_transport::ServiceRequest;

#[test]
fn dormant_inspector_skips_socket_and_service_probes_until_first_open() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TestCorePlugins,
        RegistryPlugin,
        JobsPlugin,
        InspectProbePlugin,
        InspectorPlugin,
    ));
    app.world_mut()
        .spawn(PageHydration::<InspectorPlugin>::default());

    app.world_mut().spawn(PageMetadata {
        url: "app://start/".into(),
        title: "Start".into(),
        ..Default::default()
    });
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<InspectorPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );
    assert_eq!(
        app.world_mut()
            .query::<&Watchers>()
            .single(app.world())
            .unwrap()
            .count,
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&Operation>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );

    app.world_mut().spawn((
        PageMetadata {
            url: "app://inspect/ecs".into(),
            title: "Debug".into(),
            ..Default::default()
        },
        Session::default(),
    ));
    app.update();
    app.update();

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<InspectorPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert_eq!(
        app.world_mut()
            .query::<&Watchers>()
            .single(app.world())
            .unwrap()
            .count,
        1
    );
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count()
            >= 1
    );
}
