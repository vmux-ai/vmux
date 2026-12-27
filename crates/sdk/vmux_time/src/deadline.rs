use std::marker::PhantomData;

use bevy_app::{App, First, Last, Plugin};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use web_time::{Duration, Instant};

pub use crate::scheduler::{DeadlineScheduler, DeadlineSchedulerHandle, DeadlineSchedulerOps};
use crate::scheduler::{DeadlineSchedulerIndex, Key};
use crate::{Clock, Throttle, ThrottlePolicy, TimePlugin};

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

impl<T: Send + Sync + 'static> DeadlineReached<T> {
    pub fn new(entity: Entity) -> Self {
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

impl<T: Send + Sync + 'static> Deadline<T> {
    pub fn at(at: Instant) -> Self {
        Self {
            at,
            marker: PhantomData,
        }
    }

    pub fn after(clock: &Clock, duration: Duration) -> Self {
        Self::at(clock.deadline(duration))
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub struct DeadlineSync<'w, 's, T: Send + Sync + 'static> {
    clock: Option<Res<'w, Clock>>,
    deadlines: Query<'w, 's, &'static Deadline<T>>,
    commands: Commands<'w, 's>,
}

impl<T: Send + Sync + 'static> DeadlineSync<'_, '_, T> {
    pub fn now(&self) -> Instant {
        self.clock
            .as_deref()
            .map_or_else(Instant::now, |clock| clock.now())
    }

    pub fn sync(&mut self, entity: Entity, due: Option<Instant>) {
        let current = self.deadlines.get(entity).ok();
        if let Some(due) = due {
            if self.clock.is_some() && current.is_none_or(|deadline| deadline.at != due) {
                self.commands
                    .entity(entity)
                    .try_insert(Deadline::<T>::at(due));
            }
        } else if current.is_some() {
            self.commands.entity(entity).try_remove::<Deadline<T>>();
        }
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

impl<T: Send + Sync + 'static> Debounce<T> {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            max_wait: None,
            first_at: None,
            due_at: None,
            marker: PhantomData,
        }
    }

    pub fn after(clock: &Clock, window: Duration) -> Self {
        Self {
            window,
            max_wait: None,
            first_at: Some(clock.now()),
            due_at: Some(clock.deadline(window)),
            marker: PhantomData,
        }
    }

    pub fn with_max_wait(mut self, max_wait: Duration) -> Self {
        self.max_wait = Some(max_wait);
        if let (Some(first), Some(due)) = (self.first_at, self.due_at) {
            let cap = ThrottlePolicy::add_duration(first, max_wait);
            self.due_at = Some(due.min(cap));
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffPolicy {
    pub initial: Duration,
    pub max: Duration,
    pub max_attempts: Option<u32>,
    pub jitter_bps: u16,
}

impl BackoffPolicy {
    pub const fn exponential(initial: Duration, max: Duration) -> Self {
        Self {
            initial,
            max,
            max_attempts: None,
            jitter_bps: 0,
        }
    }

    pub const fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = Some(max_attempts);
        self
    }

    pub const fn with_jitter_bps(mut self, bps: u16) -> Self {
        self.jitter_bps = if bps > 10_000 { 10_000 } else { bps };
        self
    }

    pub const fn exhausted(&self, attempts: u32) -> bool {
        match self.max_attempts {
            Some(limit) => attempts >= limit,
            None => false,
        }
    }

    pub fn delay_for(&self, attempt: u32) -> Duration {
        self.delay_for_seeded(attempt, 0)
    }

    pub fn delay_for_seeded(&self, attempt: u32, seed: u64) -> Duration {
        if self.initial.is_zero() {
            return Duration::ZERO;
        }
        let cap = self.max.max(self.initial);
        let mut base = self.initial;
        for _ in 0..attempt {
            if base >= cap {
                base = cap;
                break;
            }
            base = base.saturating_mul(2).min(cap);
        }
        if self.jitter_bps == 0 {
            return base;
        }
        let bps = u128::from(self.jitter_bps.min(10_000));
        let base_nanos = base.as_nanos();
        let spread = base_nanos.saturating_mul(bps) / 10_000;
        if spread == 0 {
            return base;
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
        Duration::new(secs, (nanos % 1_000_000_000) as u32)
    }

    pub fn next_delay(&self, attempts: &mut u32) -> Option<Duration> {
        self.next_delay_seeded(attempts, 0)
    }

    pub fn next_delay_seeded(&self, attempts: &mut u32, seed: u64) -> Option<Duration> {
        if self.exhausted(*attempts) {
            return None;
        }
        let delay = self.delay_for_seeded(*attempts, seed);
        *attempts = attempts.saturating_add(1);
        Some(delay)
    }

    pub fn reset(&self, attempts: &mut u32) {
        *attempts = 0;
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

impl<T: Send + Sync + 'static> RetryBackoff<T> {
    pub fn new(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
            next_retry: None,
            marker: PhantomData,
        }
    }

    pub fn exponential(initial: Duration, max: Duration) -> Self {
        Self::new(BackoffPolicy::exponential(initial, max))
    }

    pub fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.policy = self.policy.with_max_attempts(max_attempts);
        self
    }

    pub fn scheduled(policy: BackoffPolicy, clock: &Clock) -> Self {
        Self::new(policy).with_failure(clock)
    }

    pub fn with_failure(mut self, clock: &Clock) -> Self {
        if self.policy.exhausted(self.attempts) {
            self.next_retry = None;
            return self;
        }
        let delay = self.policy.delay_for(self.attempts);
        self.attempts = self.attempts.saturating_add(1);
        self.next_retry = Some(clock.deadline(delay));
        self
    }

    pub fn reset_state(mut self) -> Self {
        self.attempts = 0;
        self.next_retry = None;
        self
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
        DeadlineSchedulerOps(scheduler).schedule(Key::deadline::<T>(context.entity), at, !is_fake);
    }
}

fn unregister<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        DeadlineSchedulerOps(scheduler).cancel(Key::deadline::<T>(context.entity));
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
        None => ThrottlePolicy::add_duration(now, debounce.window),
    };
    let at = match debounce.max_wait {
        Some(limit) => candidate.min(ThrottlePolicy::add_duration(first, limit)),
        None => candidate,
    };
    debounce.due_at = Some(at);
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        DeadlineSchedulerOps(scheduler).schedule(Key::debounce::<T>(context.entity), at, !is_fake);
    }
}

fn unregister_debounce<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        DeadlineSchedulerOps(scheduler).cancel(Key::debounce::<T>(context.entity));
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
        match next {
            Some(at) => DeadlineSchedulerOps(scheduler).schedule(
                Key::retry::<T>(context.entity),
                at,
                !is_fake,
            ),
            None => DeadlineSchedulerOps(scheduler).cancel(Key::retry::<T>(context.entity)),
        }
    }
}

fn unregister_retry<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        DeadlineSchedulerOps(scheduler).cancel(Key::retry::<T>(context.entity));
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
    let ops = DeadlineSchedulerOps(scheduler);
    for (entity, deadline) in &deadlines {
        if now < deadline.at {
            continue;
        }
        ops.cancel(Key::deadline::<T>(entity));
        commands
            .entity(entity)
            .remove::<Deadline<T>>()
            .trigger(DeadlineReached::<T>::new);
    }
    for (entity, debounce) in &debounces {
        if debounce.due_at.is_none_or(|at| now < at) {
            continue;
        }
        ops.cancel(Key::debounce::<T>(entity));
        commands
            .entity(entity)
            .remove::<Debounce<T>>()
            .trigger(DeadlineReached::<T>::new);
    }
    for (entity, mut retry) in &mut retries {
        if retry.next_retry.is_none_or(|at| now < at) {
            continue;
        }
        retry.next_retry = None;
        ops.cancel(Key::retry::<T>(entity));
        commands.entity(entity).trigger(DeadlineReached::<T>::new);
    }
    for (entity, mut throttle) in &mut throttles {
        if throttle.trailing_due.is_none_or(|at| now < at) {
            continue;
        }
        throttle.trailing_due = None;
        throttle.last_fired = Some(now);
        ops.cancel(Key::throttle::<T>(entity));
        commands.entity(entity).trigger(DeadlineReached::<T>::new);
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
    let ops = DeadlineSchedulerOps(scheduler);
    for (entity, deadline) in &deadlines {
        ops.schedule(Key::deadline::<T>(entity), deadline.at, allow_worker);
    }
    for (entity, mut debounce) in &mut debounces {
        let first = *debounce.first_at.get_or_insert(now);
        let candidate = match debounce.due_at {
            Some(at) => at,
            None => ThrottlePolicy::add_duration(now, debounce.window),
        };
        let at = match debounce.max_wait {
            Some(limit) => candidate.min(ThrottlePolicy::add_duration(first, limit)),
            None => candidate,
        };
        debounce.due_at = Some(at);
        ops.schedule(Key::debounce::<T>(entity), at, allow_worker);
    }
    for (entity, retry) in &retries {
        match retry.next_retry {
            Some(at) => ops.schedule(Key::retry::<T>(entity), at, allow_worker),
            None => ops.cancel(Key::retry::<T>(entity)),
        }
    }
    for (entity, throttle) in &throttles {
        match throttle.trailing_due {
            Some(at) => ops.schedule(Key::throttle::<T>(entity), at, allow_worker),
            None => ops.cancel(Key::throttle::<T>(entity)),
        }
    }
}
