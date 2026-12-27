use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::time::Clock;

#[vmux_ecs::system_set]
pub enum RetrySet {
    Record,
    Fire,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay_ms: 100,
            max_delay_ms: 30_000,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetryState {
    pub attempts: u32,
    pub next_retry_at_ms: Option<u64>,
}

#[derive(Message, PartialEq, Eq)]
pub struct RetryAttemptFailed<T: Send + Sync + 'static> {
    pub entity: Entity,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for RetryAttemptFailed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for RetryAttemptFailed<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for RetryAttemptFailed<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetryAttemptFailed")
            .field("entity", &self.entity)
            .finish()
    }
}

impl<T: Send + Sync + 'static> From<Entity> for RetryAttemptFailed<T> {
    fn from(entity: Entity) -> Self {
        Self {
            entity,
            marker: PhantomData,
        }
    }
}

#[derive(Message, PartialEq, Eq)]
pub struct RetryScheduled<T: Send + Sync + 'static> {
    pub entity: Entity,
    pub attempt: u32,
    pub retry_at_ms: u64,
    pub delay_ms: u64,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for RetryScheduled<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for RetryScheduled<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for RetryScheduled<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetryScheduled")
            .field("entity", &self.entity)
            .field("attempt", &self.attempt)
            .field("retry_at_ms", &self.retry_at_ms)
            .field("delay_ms", &self.delay_ms)
            .finish()
    }
}

#[derive(Message, PartialEq, Eq)]
pub struct RetryReady<T: Send + Sync + 'static> {
    pub entity: Entity,
    pub attempt: u32,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for RetryReady<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for RetryReady<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for RetryReady<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetryReady")
            .field("entity", &self.entity)
            .field("attempt", &self.attempt)
            .finish()
    }
}

#[derive(Message, PartialEq, Eq)]
pub struct RetryExhausted<T: Send + Sync + 'static> {
    pub entity: Entity,
    pub attempts: u32,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for RetryExhausted<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for RetryExhausted<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for RetryExhausted<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetryExhausted")
            .field("entity", &self.entity)
            .field("attempts", &self.attempts)
            .finish()
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
#[vmux_ecs::phantom_default(clone, copy)]
struct RetryWaiting<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

#[derive(Resource)]
struct RetryRegistered<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

#[vmux_ecs::phantom_default]
pub struct RetryPlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Send + Sync + 'static> Plugin for RetryPlugin<T> {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RetryRegistered<T>>() {
            return;
        }
        app.init_resource::<Clock>()
            .insert_resource(RetryRegistered::<T>(PhantomData))
            .add_message::<RetryAttemptFailed<T>>()
            .add_message::<RetryScheduled<T>>()
            .add_message::<RetryReady<T>>()
            .add_message::<RetryExhausted<T>>()
            .configure_sets(Update, (RetrySet::Record, RetrySet::Fire).chain())
            .add_systems(
                Update,
                (record_failures::<T>, ApplyDeferred)
                    .chain()
                    .in_set(RetrySet::Record),
            )
            .add_systems(
                Update,
                (fire_due_retries::<T>, ApplyDeferred)
                    .chain()
                    .in_set(RetrySet::Fire),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn record_failures<T: Send + Sync + 'static>(
    mut failures: MessageReader<RetryAttemptFailed<T>>,
    clock: Res<Clock>,
    mut states: Query<(&RetryPolicy, &mut RetryState)>,
    mut scheduled: MessageWriter<RetryScheduled<T>>,
    mut exhausted: MessageWriter<RetryExhausted<T>>,
    mut commands: Commands,
) {
    let now_ms = clock.unix_millis().max(0) as u64;
    for failure in failures.read() {
        let Ok((policy, mut state)) = states.get_mut(failure.entity) else {
            continue;
        };
        state.attempts = state.attempts.saturating_add(1);
        if state.attempts >= policy.max_attempts {
            state.next_retry_at_ms = None;
            commands
                .entity(failure.entity)
                .try_remove::<RetryWaiting<T>>();
            exhausted.write(RetryExhausted {
                entity: failure.entity,
                attempts: state.attempts,
                marker: PhantomData,
            });
            continue;
        }
        let shift = state.attempts.saturating_sub(1).min(63);
        let factor = 1u64 << shift;
        let delay_ms = policy
            .base_delay_ms
            .saturating_mul(factor)
            .min(policy.max_delay_ms);
        let retry_at_ms = now_ms.saturating_add(delay_ms);
        state.next_retry_at_ms = Some(retry_at_ms);
        commands
            .entity(failure.entity)
            .try_insert(RetryWaiting::<T>::default());
        scheduled.write(RetryScheduled {
            entity: failure.entity,
            attempt: state.attempts,
            retry_at_ms,
            delay_ms,
            marker: PhantomData,
        });
    }
}

fn fire_due_retries<T: Send + Sync + 'static>(
    clock: Res<Clock>,
    mut waiting: Populated<(Entity, &mut RetryState), With<RetryWaiting<T>>>,
    mut ready: MessageWriter<RetryReady<T>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now_ms = clock.unix_millis().max(0) as u64;
    let mut fired = false;
    for (entity, mut state) in &mut waiting {
        let Some(retry_at_ms) = state.next_retry_at_ms else {
            commands.entity(entity).try_remove::<RetryWaiting<T>>();
            continue;
        };
        if now_ms < retry_at_ms {
            continue;
        }
        state.next_retry_at_ms = None;
        commands.entity(entity).try_remove::<RetryWaiting<T>>();
        ready.write(RetryReady {
            entity,
            attempt: state.attempts,
            marker: PhantomData,
        });
        fired = true;
    }
    if fired && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}
