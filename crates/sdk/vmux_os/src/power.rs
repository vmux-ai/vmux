use std::mem;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::platform::power::{NativeAssertionGuard, PlatformPowerPlugin};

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
            .add_plugins(PlatformPowerPlugin)
            .add_observer(on_insert_mock_blocker)
            .add_observer(on_remove_blocker)
            .add_observer(on_replace_mock_guard)
            .add_systems(
                Startup,
                (
                    sample_mock_state.pipe(apply_state),
                    acquire_initial_mock_blockers,
                )
                    .run_if(resource_exists::<MockPowerBackend>),
            )
            .add_systems(
                Update,
                (
                    sample_mock_state
                        .pipe(apply_state)
                        .run_if(on_message::<RefreshPowerStateRequest>),
                    drain_lifecycle,
                )
                    .run_if(resource_exists::<MockPowerBackend>)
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
    native: Option<NativeAssertionGuard>,
    mock: Option<MockAssertionLease>,
}

impl From<NativeAssertionGuard> for SleepAssertionGuard {
    fn from(native: NativeAssertionGuard) -> Self {
        Self {
            native: Some(native),
            mock: None,
        }
    }
}

impl Drop for SleepAssertionGuard {
    fn drop(&mut self) {
        let _ = self.native.take();
    }
}

#[derive(Clone, Copy, Debug)]
struct MockAssertionLease {
    id: u64,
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
    pub released: Vec<u64>,
}

fn sample_mock_state(mock: Res<MockPowerBackend>) -> PowerState {
    mock.snapshot.clone()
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
    for _ in 0..mem::take(&mut backend.pending_will_sleep) {
        will_sleep.write(SystemWillSleep);
    }
    for _ in 0..mem::take(&mut backend.pending_did_wake) {
        did_wake.write(SystemDidWake);
    }
    for _ in 0..mem::take(&mut backend.pending_screen_locked) {
        screen_locked.write(ScreenLocked);
    }
    for _ in 0..mem::take(&mut backend.pending_screen_unlocked) {
        screen_unlocked.write(ScreenUnlocked);
    }
}

fn on_insert_mock_blocker(
    trigger: On<Insert<SleepBlocker>>,
    blockers: Query<&SleepBlocker>,
    mut commands: Commands,
    mut mock: Option<ResMut<MockPowerBackend>>,
) {
    let Some(backend) = mock.as_deref_mut() else {
        return;
    };
    let entity = trigger.entity;
    let Ok(blocker) = blockers.get(entity) else {
        return;
    };
    backend.next_assertion_id = backend.next_assertion_id.saturating_add(1);
    let id = backend.next_assertion_id;
    backend
        .acquired
        .push((id, blocker.kind, blocker.reason.clone()));
    commands.entity(entity).try_insert(SleepAssertionGuard {
        native: None,
        mock: Some(MockAssertionLease { id }),
    });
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

fn on_replace_mock_guard(
    trigger: On<Discard<SleepAssertionGuard>>,
    guards: Query<&SleepAssertionGuard>,
    mut mock: Option<ResMut<MockPowerBackend>>,
) {
    let Some(backend) = mock.as_deref_mut() else {
        return;
    };
    if let Ok(guard) = guards.get(trigger.entity)
        && let Some(lease) = guard.mock
    {
        backend.released.push(lease.id);
    }
}

fn acquire_initial_mock_blockers(
    mut commands: Commands,
    blockers: Populated<(Entity, &SleepBlocker), Without<SleepAssertionGuard>>,
    mut backend: ResMut<MockPowerBackend>,
) {
    for (entity, blocker) in &blockers {
        backend.next_assertion_id = backend.next_assertion_id.saturating_add(1);
        let id = backend.next_assertion_id;
        backend
            .acquired
            .push((id, blocker.kind, blocker.reason.clone()));
        commands.entity(entity).insert(SleepAssertionGuard {
            native: None,
            mock: Some(MockAssertionLease { id }),
        });
    }
}
