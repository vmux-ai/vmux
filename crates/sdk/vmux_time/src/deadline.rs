use std::any::TypeId;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, First, Last, Plugin};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

pub use crate::scheduler::{DeadlineScheduler, DeadlineSchedulerHandle};
use crate::scheduler::{DeadlineSchedulerIndex, Key, ScheduleUpdate, Slot};
use crate::{Clock, Instant, Throttle, TimePlugin};

#[cfg(test)]
mod tests;

pub struct DeadlinePlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Send + Sync + 'static> Default for DeadlinePlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Plugin for DeadlinePlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_systems(First, fire::<T>.in_set(DeadlineSet::Fire))
            .add_systems(Last, sync::<T>.in_set(DeadlineSet::Sync));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TimePlugin>(),
            "DeadlinePlugin requires TimePlugin"
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeadlineSet {
    Wake,
    Fire,
    Sync,
}

#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct DeadlineReached<T: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> From<Entity> for DeadlineReached<T> {
    fn from(entity: Entity) -> Self {
        Self {
            entity,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug)]
#[component(on_insert = register::<T>, on_discard = unregister::<T>)]
pub struct Deadline<T: Send + Sync + 'static> {
    pub at: Instant,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for Deadline<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for Deadline<T> {}

impl<T: Send + Sync + 'static> PartialEq for Deadline<T> {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at
    }
}

impl<T: Send + Sync + 'static> Eq for Deadline<T> {}

impl<T: Send + Sync + 'static> From<Instant> for Deadline<T> {
    fn from(at: Instant) -> Self {
        Self {
            at,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> From<(&Clock, Duration)> for Deadline<T> {
    fn from((clock, duration): (&Clock, Duration)) -> Self {
        Self::from(clock.deadline(duration))
    }
}

#[derive(Component, Debug)]
#[component(on_insert = register_debounce::<T>, on_discard = unregister_debounce::<T>)]
pub struct Debounce<T: Send + Sync + 'static> {
    pub window: Duration,
    pub max_wait: Option<Duration>,
    pub first_at: Option<Instant>,
    pub due_at: Option<Instant>,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for Debounce<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for Debounce<T> {}

impl<T: Send + Sync + 'static> From<Duration> for Debounce<T> {
    fn from(window: Duration) -> Self {
        Self {
            window,
            max_wait: None,
            first_at: None,
            due_at: None,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> From<(&Clock, Duration)> for Debounce<T> {
    fn from((clock, window): (&Clock, Duration)) -> Self {
        Self {
            window,
            max_wait: None,
            first_at: Some(clock.now()),
            due_at: Some(clock.deadline(window)),
            marker: PhantomData,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffDelay(pub Duration);

impl From<(BackoffPolicy, u32, u64)> for BackoffDelay {
    fn from((policy, attempt, seed): (BackoffPolicy, u32, u64)) -> Self {
        if policy.initial.is_zero() {
            return Self(Duration::ZERO);
        }
        let cap = policy.max.max(policy.initial);
        let mut base = policy.initial;
        for _ in 0..attempt {
            if base >= cap {
                base = cap;
                break;
            }
            base = base.saturating_mul(2).min(cap);
        }
        if policy.jitter_bps == 0 {
            return Self(base);
        }
        let bps = u128::from(policy.jitter_bps.min(10_000));
        let base_nanos = base.as_nanos();
        let spread = base_nanos.saturating_mul(bps) / 10_000;
        if spread == 0 {
            return Self(base);
        }
        let mut z = seed.wrapping_add(u64::from(attempt).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let mix = z ^ (z >> 31);
        let span = spread.saturating_mul(2).saturating_add(1);
        let offset = u128::from(mix) % span;
        let nanos = base_nanos
            .saturating_sub(spread)
            .saturating_add(offset)
            .min(cap.as_nanos());
        let secs = (nanos / 1_000_000_000).min(u128::from(u64::MAX)) as u64;
        Self(Duration::new(secs, (nanos % 1_000_000_000) as u32))
    }
}

impl From<(BackoffPolicy, u32)> for BackoffDelay {
    fn from((policy, attempt): (BackoffPolicy, u32)) -> Self {
        Self::from((policy, attempt, 0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffPolicy {
    pub initial: Duration,
    pub max: Duration,
    pub max_attempts: Option<u32>,
    pub jitter_bps: u16,
}

impl From<(Duration, Duration)> for BackoffPolicy {
    fn from((initial, max): (Duration, Duration)) -> Self {
        Self {
            initial,
            max,
            max_attempts: None,
            jitter_bps: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextBackoff(pub Option<Duration>);

impl From<(BackoffPolicy, &mut u32)> for NextBackoff {
    fn from((policy, attempts): (BackoffPolicy, &mut u32)) -> Self {
        if policy.max_attempts.is_some_and(|limit| *attempts >= limit) {
            return Self(None);
        }
        let delay = BackoffDelay::from((policy, *attempts, 0)).0;
        *attempts = attempts.saturating_add(1);
        Self(Some(delay))
    }
}

#[derive(Component, Debug)]
#[component(on_insert = register_retry::<T>, on_discard = unregister_retry::<T>)]
pub struct RetryBackoff<T: Send + Sync + 'static> {
    pub policy: BackoffPolicy,
    pub attempts: u32,
    pub next_retry: Option<Instant>,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for RetryBackoff<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for RetryBackoff<T> {}

impl<T: Send + Sync + 'static> From<BackoffPolicy> for RetryBackoff<T> {
    fn from(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
            next_retry: None,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> From<(BackoffPolicy, &Clock)> for RetryBackoff<T> {
    fn from((policy, clock): (BackoffPolicy, &Clock)) -> Self {
        Self::from((Self::from(policy), clock))
    }
}

impl<T: Send + Sync + 'static> From<(Self, &Clock)> for RetryBackoff<T> {
    fn from((mut retry, clock): (Self, &Clock)) -> Self {
        if retry
            .policy
            .max_attempts
            .is_some_and(|limit| retry.attempts >= limit)
        {
            retry.next_retry = None;
            return retry;
        }
        let delay = BackoffDelay::from((retry.policy, retry.attempts)).0;
        retry.attempts = retry.attempts.saturating_add(1);
        retry.next_retry = Some(clock.deadline(delay));
        retry
    }
}

fn register<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    let Some(deadline) = world.get::<Deadline<T>>(context.entity) else {
        return;
    };
    let at = deadline.at;
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| clock.is_fake());
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let key = Key::from((context.entity, TypeId::of::<T>(), Slot::Deadline));
        let _ = ScheduleUpdate::from((&scheduler.0, key, at, !is_fake));
    }
}

fn unregister<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key::from((context.entity, TypeId::of::<T>(), Slot::Deadline)),
        ));
    }
}

fn register_debounce<T: Send + Sync + 'static>(mut world: DeferredWorld, context: HookContext) {
    let now = world
        .get_resource::<Clock>()
        .map_or_else(Instant::now, |clock| clock.now());
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| clock.is_fake());
    let Some(mut debounce) = world.get_mut::<Debounce<T>>(context.entity) else {
        return;
    };
    let first = *debounce.first_at.get_or_insert(now);
    let candidate = match debounce.due_at {
        Some(at) => at,
        None => now
            .checked_add(debounce.window)
            .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
            .unwrap_or(now),
    };
    let at = match debounce.max_wait {
        Some(limit) => {
            let cap = first
                .checked_add(limit)
                .or_else(|| first.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                .unwrap_or(first);
            candidate.min(cap)
        }
        None => candidate,
    };
    debounce.due_at = Some(at);
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let key = Key::from((context.entity, TypeId::of::<T>(), Slot::Debounce));
        let _ = ScheduleUpdate::from((&scheduler.0, key, at, !is_fake));
    }
}

fn unregister_debounce<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key::from((context.entity, TypeId::of::<T>(), Slot::Debounce)),
        ));
    }
}

fn register_retry<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    let Some(retry) = world.get::<RetryBackoff<T>>(context.entity) else {
        return;
    };
    let next = retry.next_retry;
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| clock.is_fake());
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let key = Key::from((context.entity, TypeId::of::<T>(), Slot::Retry));
        match next {
            Some(at) => {
                let _ = ScheduleUpdate::from((&scheduler.0, key, at, !is_fake));
            }
            None => {
                let _ = ScheduleUpdate::from((&scheduler.0, key));
            }
        }
    }
}

fn unregister_retry<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key::from((context.entity, TypeId::of::<T>(), Slot::Retry)),
        ));
    }
}

fn fire<T: Send + Sync + 'static>(
    clock: Option<Res<Clock>>,
    schedulers: Query<&DeadlineScheduler>,
    deadlines: Query<(Entity, &Deadline<T>)>,
    debounces: Query<(Entity, &Debounce<T>)>,
    mut retries: Query<(Entity, &mut RetryBackoff<T>)>,
    mut throttles: Query<(Entity, &mut Throttle<T>)>,
    mut commands: Commands,
) {
    let (Some(clock), Ok(scheduler)) = (clock, schedulers.single()) else {
        return;
    };
    let now = clock.now();
    let kind = TypeId::of::<T>();
    for (entity, deadline) in &deadlines {
        if now < deadline.at {
            continue;
        }
        let _ = ScheduleUpdate::from((&scheduler.0, Key::from((entity, kind, Slot::Deadline))));
        commands
            .entity(entity)
            .remove::<Deadline<T>>()
            .trigger(DeadlineReached::<T>::from);
    }
    for (entity, debounce) in &debounces {
        if debounce.due_at.is_none_or(|at| now < at) {
            continue;
        }
        let _ = ScheduleUpdate::from((&scheduler.0, Key::from((entity, kind, Slot::Debounce))));
        commands
            .entity(entity)
            .remove::<Debounce<T>>()
            .trigger(DeadlineReached::<T>::from);
    }
    for (entity, mut retry) in &mut retries {
        if retry.next_retry.is_none_or(|at| now < at) {
            continue;
        }
        retry.next_retry = None;
        let _ = ScheduleUpdate::from((&scheduler.0, Key::from((entity, kind, Slot::Retry))));
        commands.entity(entity).trigger(DeadlineReached::<T>::from);
    }
    for (entity, mut throttle) in &mut throttles {
        if throttle.trailing_due.is_none_or(|at| now < at) {
            continue;
        }
        throttle.trailing_due = None;
        throttle.last_fired = Some(now);
        let _ = ScheduleUpdate::from((&scheduler.0, Key::from((entity, kind, Slot::Throttle))));
        commands.entity(entity).trigger(DeadlineReached::<T>::from);
    }
}

fn sync<T: Send + Sync + 'static>(
    clock: Option<Res<Clock>>,
    schedulers: Query<&DeadlineScheduler>,
    deadlines: Query<(Entity, &Deadline<T>), Changed<Deadline<T>>>,
    mut debounces: Query<(Entity, &mut Debounce<T>), Changed<Debounce<T>>>,
    retries: Query<(Entity, &RetryBackoff<T>), Changed<RetryBackoff<T>>>,
    throttles: Query<(Entity, &Throttle<T>), Changed<Throttle<T>>>,
) {
    let (Some(clock), Ok(scheduler)) = (clock, schedulers.single()) else {
        return;
    };
    let allow_worker = !clock.is_fake();
    let now = clock.now();
    let kind = TypeId::of::<T>();
    for (entity, deadline) in &deadlines {
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key::from((entity, kind, Slot::Deadline)),
            deadline.at,
            allow_worker,
        ));
    }
    for (entity, mut debounce) in &mut debounces {
        let first = *debounce.first_at.get_or_insert(now);
        let candidate = match debounce.due_at {
            Some(at) => at,
            None => now
                .checked_add(debounce.window)
                .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                .unwrap_or(now),
        };
        let at = match debounce.max_wait {
            Some(limit) => {
                let cap = first
                    .checked_add(limit)
                    .or_else(|| first.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                    .unwrap_or(first);
                candidate.min(cap)
            }
            None => candidate,
        };
        debounce.due_at = Some(at);
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key::from((entity, kind, Slot::Debounce)),
            at,
            allow_worker,
        ));
    }
    for (entity, retry) in &retries {
        let key = Key::from((entity, kind, Slot::Retry));
        match retry.next_retry {
            Some(at) => {
                let _ = ScheduleUpdate::from((&scheduler.0, key, at, allow_worker));
            }
            None => {
                let _ = ScheduleUpdate::from((&scheduler.0, key));
            }
        }
    }
    for (entity, throttle) in &throttles {
        let key = Key::from((entity, kind, Slot::Throttle));
        match throttle.trailing_due {
            Some(at) => {
                let _ = ScheduleUpdate::from((&scheduler.0, key, at, allow_worker));
            }
            None => {
                let _ = ScheduleUpdate::from((&scheduler.0, key));
            }
        }
    }
}
