use std::sync::{Arc, Mutex};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::platform::{Host, PowerPlatform};

mod platform;

pub struct PowerPlugin;

impl Plugin for PowerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PowerState>()
            .add_message::<RefreshPowerStateRequest>()
            .add_message::<PowerStateUpdated>()
            .add_message::<SystemWillSleep>()
            .add_message::<SystemDidWake>()
            .add_message::<ScreenLocked>()
            .add_message::<ScreenUnlocked>()
            .configure_sets(Update, (PowerSet::Poll, PowerSet::SyncBlockers).chain())
            .add_observer(on_insert_blocker)
            .add_observer(on_remove_blocker)
            .add_systems(
                Startup,
                (sample_state.pipe(apply_state), acquire_initial_blockers),
            )
            .add_systems(
                Update,
                (
                    sample_state
                        .pipe(apply_state)
                        .run_if(on_message::<RefreshPowerStateRequest>),
                    drain_lifecycle.run_if(resource_exists::<MockPowerBackend>),
                )
                    .in_set(PowerSet::Poll),
            )
            .add_systems(Update, ApplyDeferred.in_set(PowerSet::SyncBlockers));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PowerSet {
    Poll,
    SyncBlockers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerSource {
    Ac,
    Battery,
    #[default]
    Unknown,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerState {
    pub source: PowerSource,
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub low_power_mode: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SleepBlockKind {
    #[default]
    PreventAppSuspension,
    PreventDisplaySleep,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[component(immutable)]
pub struct SleepBlocker {
    pub reason: String,
    pub kind: SleepBlockKind,
}

#[derive(Component, Debug)]
pub struct SleepAssertionGuard {
    native: Option<platform::NativeAssertionGuard>,
    mock: Option<MockAssertionLease>,
}

impl Drop for SleepAssertionGuard {
    fn drop(&mut self) {
        let _ = self.native.take();
        if let Some(lease) = self.mock.take()
            && let Ok(mut released) = lease.released.lock()
        {
            released.push(lease.id);
        }
    }
}

#[derive(Debug)]
struct MockAssertionLease {
    id: u64,
    released: Arc<Mutex<Vec<u64>>>,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshPowerStateRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PowerStateUpdated {
    pub previous: PowerState,
    pub current: PowerState,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemWillSleep;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemDidWake;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenLocked;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenUnlocked;

#[derive(Resource, Clone, Debug, Default)]
pub struct MockPowerBackend {
    pub snapshot: PowerState,
    pub pending_will_sleep: u32,
    pub pending_did_wake: u32,
    pub pending_screen_locked: u32,
    pub pending_screen_unlocked: u32,
    pub next_assertion_id: u64,
    pub acquired: Vec<(u64, SleepBlockKind, String)>,
    pub released: Arc<Mutex<Vec<u64>>>,
}

fn sample_state(mock: Option<Res<MockPowerBackend>>) -> PowerState {
    match mock {
        Some(backend) => backend.snapshot.clone(),
        None => Host::read_state(),
    }
}

fn apply_state(
    In(next): In<PowerState>,
    mut state: ResMut<PowerState>,
    mut updated: MessageWriter<PowerStateUpdated>,
) {
    if next != *state {
        let previous = state.clone();
        *state = next.clone();
        updated.write(PowerStateUpdated {
            previous,
            current: next,
        });
    }
}

fn drain_lifecycle(
    mut backend: ResMut<MockPowerBackend>,
    mut will_sleep: MessageWriter<SystemWillSleep>,
    mut did_wake: MessageWriter<SystemDidWake>,
    mut screen_locked: MessageWriter<ScreenLocked>,
    mut screen_unlocked: MessageWriter<ScreenUnlocked>,
) {
    for _ in 0..std::mem::take(&mut backend.pending_will_sleep) {
        will_sleep.write(SystemWillSleep);
    }
    for _ in 0..std::mem::take(&mut backend.pending_did_wake) {
        did_wake.write(SystemDidWake);
    }
    for _ in 0..std::mem::take(&mut backend.pending_screen_locked) {
        screen_locked.write(ScreenLocked);
    }
    for _ in 0..std::mem::take(&mut backend.pending_screen_unlocked) {
        screen_unlocked.write(ScreenUnlocked);
    }
}

fn on_insert_blocker(
    trigger: On<Insert<SleepBlocker>>,
    blockers: Query<&SleepBlocker>,
    mut commands: Commands,
    mut mock: Option<ResMut<MockPowerBackend>>,
) {
    let entity = trigger.entity;
    let Ok(blocker) = blockers.get(entity) else {
        return;
    };
    if let Some(backend) = mock.as_deref_mut() {
        backend.next_assertion_id = backend.next_assertion_id.saturating_add(1);
        let id = backend.next_assertion_id;
        backend
            .acquired
            .push((id, blocker.kind, blocker.reason.clone()));
        commands.entity(entity).try_insert(SleepAssertionGuard {
            native: None,
            mock: Some(MockAssertionLease {
                id,
                released: Arc::clone(&backend.released),
            }),
        });
    } else if let Ok(native) = Host::acquire_assertion(blocker.kind, &blocker.reason) {
        commands.entity(entity).try_insert(SleepAssertionGuard {
            native: Some(native),
            mock: None,
        });
    }
}

fn on_remove_blocker(
    trigger: On<Remove<SleepBlocker>>,
    guards: Query<(), With<SleepAssertionGuard>>,
    mut commands: Commands,
) {
    if guards.contains(trigger.entity) {
        commands
            .entity(trigger.entity)
            .try_remove::<SleepAssertionGuard>();
    }
}

fn acquire_initial_blockers(
    mut commands: Commands,
    blockers: Populated<(Entity, &SleepBlocker), Without<SleepAssertionGuard>>,
    mut mock: Option<ResMut<MockPowerBackend>>,
) {
    for (entity, blocker) in &blockers {
        if let Some(backend) = mock.as_deref_mut() {
            backend.next_assertion_id = backend.next_assertion_id.saturating_add(1);
            let id = backend.next_assertion_id;
            backend
                .acquired
                .push((id, blocker.kind, blocker.reason.clone()));
            commands.entity(entity).insert(SleepAssertionGuard {
                native: None,
                mock: Some(MockAssertionLease {
                    id,
                    released: Arc::clone(&backend.released),
                }),
            });
        } else if let Ok(native) = Host::acquire_assertion(blocker.kind, &blocker.reason) {
            commands.entity(entity).insert(SleepAssertionGuard {
                native: Some(native),
                mock: None,
            });
        }
    }
}
