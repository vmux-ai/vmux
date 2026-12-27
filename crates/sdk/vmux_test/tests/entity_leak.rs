use std::panic;
use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::{Component, Name};
use vmux_ecs::{OperationBundle, OperationCompleted, OperationState};
use vmux_test::{EntityLeakAssertion, TestApp, TestDriver};

#[derive(Component)]
struct LeakedMarker;

#[test]
fn operation_plugin_has_zero_entity_leaks_over_100_cycles() {
    let mut harness = TestApp::new(1_700_000_000_000);

    let _ = EntityLeakAssertion::from((&mut harness.app, 100, |app: &mut App| {
        let op = app
            .world_mut()
            .spawn(OperationBundle::named("leak.op"))
            .id();
        app.update();
        app.world_mut().trigger(OperationCompleted {
            entity: op,
            result: Ok(()),
        });
        app.update();
        assert_eq!(
            app.world().get::<OperationState>(op),
            Some(&OperationState::Succeeded)
        );
        TestDriver(app).advance(Duration::from_secs(301));
        app.update();
    }));
}

#[test]
fn assert_zero_entity_leak_reports_leaked_entity_name_and_components() {
    let result = panic::catch_unwind(|| {
        let mut harness = TestApp::new(1_700_000_000_000);
        let _ = EntityLeakAssertion::from((&mut harness.app, 2, |app: &mut App| {
            app.world_mut()
                .spawn((Name::new("intentional-leak"), LeakedMarker));
            app.update();
        }));
    });

    let err = result.expect_err("expected entity leak panic");
    let message = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(message.contains("entity leak detected"), "{message}");
    assert!(message.contains("intentional-leak"), "{message}");
    assert!(message.contains("LeakedMarker"), "{message}");
}
