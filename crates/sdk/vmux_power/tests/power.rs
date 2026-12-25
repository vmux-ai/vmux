use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_power::{
    MockPowerBackend, PowerPlugin, PowerSet, PowerSource, PowerState, PowerStateUpdated,
    RefreshPowerStateRequest, ScreenLocked, ScreenUnlocked, SleepAssertionGuard, SleepBlockKind,
    SleepBlocker, SystemDidWake, SystemWillSleep,
};

#[derive(Resource, Default)]
struct RecordedUpdates {
    updates: Vec<PowerStateUpdated>,
    will_sleep: usize,
    did_wake: usize,
    screen_locked: usize,
    screen_unlocked: usize,
}

fn collect_updates(
    mut updates: MessageReader<PowerStateUpdated>,
    mut recorded: ResMut<RecordedUpdates>,
) {
    for event in updates.read() {
        recorded.updates.push(event.clone());
    }
}

fn collect_sleep_events(
    mut will_sleep: MessageReader<SystemWillSleep>,
    mut did_wake: MessageReader<SystemDidWake>,
    mut recorded: ResMut<RecordedUpdates>,
) {
    recorded.will_sleep += will_sleep.read().count();
    recorded.did_wake += did_wake.read().count();
}

fn collect_lock_events(
    mut screen_locked: MessageReader<ScreenLocked>,
    mut screen_unlocked: MessageReader<ScreenUnlocked>,
    mut recorded: ResMut<RecordedUpdates>,
) {
    recorded.screen_locked += screen_locked.read().count();
    recorded.screen_unlocked += screen_unlocked.read().count();
}

fn make_mock_app(initial: PowerState) -> App {
    let mut app = App::new();
    app.insert_resource(MockPowerBackend {
        snapshot: initial,
        ..Default::default()
    })
    .init_resource::<RecordedUpdates>()
    .add_plugins(PowerPlugin)
    .add_systems(
        Update,
        (collect_updates, collect_sleep_events, collect_lock_events).after(PowerSet::Poll),
    );
    app
}

#[test]
fn sleep_blocker_spawn_acquires_and_despawn_releases_assertion() {
    let mut app = make_mock_app(PowerState::default());
    app.update();

    let blocker = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "long build".to_string(),
            kind: SleepBlockKind::PreventAppSuspension,
        })
        .id();
    app.update();

    assert!(
        app.world()
            .entity(blocker)
            .contains::<SleepAssertionGuard>()
    );
    let backend = app.world().resource::<MockPowerBackend>();
    assert_eq!(
        backend.acquired,
        vec![(
            1,
            SleepBlockKind::PreventAppSuspension,
            "long build".to_string(),
        )]
    );
    assert!(backend.released.lock().unwrap().is_empty());

    app.world_mut().entity_mut(blocker).despawn();
    let backend = app.world().resource::<MockPowerBackend>();
    assert_eq!(*backend.released.lock().unwrap(), vec![1]);
}

#[test]
fn removing_sleep_blocker_component_releases_assertion_without_despawn() {
    let mut app = make_mock_app(PowerState::default());
    app.update();

    let entity = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "recording".to_string(),
            kind: SleepBlockKind::PreventDisplaySleep,
        })
        .id();
    app.update();
    assert!(app.world().entity(entity).contains::<SleepAssertionGuard>());

    app.world_mut().entity_mut(entity).remove::<SleepBlocker>();
    app.update();

    assert!(app.world().get_entity(entity).is_ok());
    assert!(!app.world().entity(entity).contains::<SleepAssertionGuard>());
    let backend = app.world().resource::<MockPowerBackend>();
    assert_eq!(*backend.released.lock().unwrap(), vec![1]);
}

#[test]
fn overlapping_sleep_blockers_are_isolated_and_release_independently() {
    let mut app = make_mock_app(PowerState::default());
    app.update();

    let first = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "sync".to_string(),
            kind: SleepBlockKind::PreventAppSuspension,
        })
        .id();
    let second = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "presentation".to_string(),
            kind: SleepBlockKind::PreventDisplaySleep,
        })
        .id();
    app.update();

    let first_id;
    let second_id;
    {
        let backend = app.world().resource::<MockPowerBackend>();
        assert_eq!(backend.acquired.len(), 2);
        first_id = backend
            .acquired
            .iter()
            .find(|(_, _, reason)| reason == "sync")
            .unwrap()
            .0;
        second_id = backend
            .acquired
            .iter()
            .find(|(_, _, reason)| reason == "presentation")
            .unwrap()
            .0;
        assert_ne!(first_id, second_id);
        assert!(backend.released.lock().unwrap().is_empty());
    }

    app.world_mut().entity_mut(first).despawn();
    {
        let backend = app.world().resource::<MockPowerBackend>();
        assert_eq!(*backend.released.lock().unwrap(), vec![first_id]);
    }
    assert!(app.world().entity(second).contains::<SleepAssertionGuard>());

    app.world_mut().entity_mut(second).despawn();
    {
        let backend = app.world().resource::<MockPowerBackend>();
        assert_eq!(*backend.released.lock().unwrap(), vec![first_id, second_id]);
    }
}

#[test]
fn mutating_sleep_blocker_replaces_assertion_guard() {
    let mut app = make_mock_app(PowerState::default());
    app.update();

    let entity = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "phase-1".to_string(),
            kind: SleepBlockKind::PreventAppSuspension,
        })
        .id();
    app.update();

    app.world_mut().entity_mut(entity).insert(SleepBlocker {
        reason: "phase-1".to_string(),
        kind: SleepBlockKind::PreventDisplaySleep,
    });
    app.update();

    let backend = app.world().resource::<MockPowerBackend>();
    assert_eq!(backend.acquired.len(), 2);
    assert_eq!(backend.acquired[1].1, SleepBlockKind::PreventDisplaySleep);
    assert_eq!(*backend.released.lock().unwrap(), vec![1]);
}

#[test]
fn refresh_request_updates_power_state_and_emits_updated_message() {
    let initial = PowerState {
        source: PowerSource::Ac,
        battery_percent: Some(100),
        charging: false,
        low_power_mode: false,
    };
    let mut app = make_mock_app(initial.clone());
    app.update();

    assert_eq!(*app.world().resource::<PowerState>(), initial);
    assert_eq!(app.world().resource::<RecordedUpdates>().updates.len(), 1);

    let on_battery = PowerState {
        source: PowerSource::Battery,
        battery_percent: Some(64),
        charging: false,
        low_power_mode: true,
    };
    app.world_mut().resource_mut::<MockPowerBackend>().snapshot = on_battery.clone();
    app.world_mut().write_message(RefreshPowerStateRequest);
    app.update();

    assert_eq!(*app.world().resource::<PowerState>(), on_battery);
    let recorded = app.world().resource::<RecordedUpdates>();
    assert_eq!(recorded.updates.len(), 2);
    assert_eq!(recorded.updates[1].previous, initial);
    assert_eq!(recorded.updates[1].current, on_battery);

    app.world_mut().write_message(RefreshPowerStateRequest);
    app.update();
    assert_eq!(app.world().resource::<RecordedUpdates>().updates.len(), 2);
}

#[test]
fn lifecycle_messages_propagate_from_backend_without_touching_os() {
    let mut app = make_mock_app(PowerState::default());
    app.update();

    {
        let mut backend = app.world_mut().resource_mut::<MockPowerBackend>();
        backend.pending_will_sleep = 1;
        backend.pending_did_wake = 2;
        backend.pending_screen_locked = 1;
        backend.pending_screen_unlocked = 3;
    }
    app.update();

    let recorded = app.world().resource::<RecordedUpdates>();
    assert_eq!(recorded.will_sleep, 1);
    assert_eq!(recorded.did_wake, 2);
    assert_eq!(recorded.screen_locked, 1);
    assert_eq!(recorded.screen_unlocked, 3);

    app.update();
    let recorded = app.world().resource::<RecordedUpdates>();
    assert_eq!(recorded.will_sleep, 1);
    assert_eq!(recorded.did_wake, 2);
    assert_eq!(recorded.screen_locked, 1);
    assert_eq!(recorded.screen_unlocked, 3);
}
