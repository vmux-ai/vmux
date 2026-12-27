use bevy_app::{App, Plugin, Startup};
use bevy_ecs::prelude::*;

use crate::power::{MockPowerBackend, SleepAssertionGuard, SleepBlocker};

pub(crate) struct PlatformPowerPlugin;

impl Plugin for PlatformPowerPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_insert_blocker).add_systems(
            Startup,
            acquire_initial_blockers.run_if(not(resource_exists::<MockPowerBackend>)),
        );
    }
}

#[derive(Debug)]
pub(crate) struct NativeAssertionGuard;

impl Drop for NativeAssertionGuard {
    fn drop(&mut self) {}
}

fn on_insert_blocker(
    trigger: On<Insert<SleepBlocker>>,
    blockers: Query<(), With<SleepBlocker>>,
    mock: Option<Res<MockPowerBackend>>,
    mut commands: Commands,
) {
    if mock.is_some() {
        return;
    }
    let entity = trigger.entity;
    if blockers.contains(entity) {
        commands
            .entity(entity)
            .try_insert(SleepAssertionGuard::from(NativeAssertionGuard));
    }
}

fn acquire_initial_blockers(
    mut commands: Commands,
    blockers: Populated<Entity, (With<SleepBlocker>, Without<SleepAssertionGuard>)>,
) {
    for entity in &blockers {
        commands
            .entity(entity)
            .insert(SleepAssertionGuard::from(NativeAssertionGuard));
    }
}
