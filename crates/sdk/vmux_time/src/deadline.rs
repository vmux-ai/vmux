use std::marker::PhantomData;

use bevy_app::{App, First, Last};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use web_time::{Duration, Instant};

use crate::driver::Key;
pub use crate::driver::{DeadlineScheduler, DeadlineSchedulerOps};
use crate::{Clock, TimePlugin};

#[vmux_macro::phantom_default]
#[vmux_macro::plugin(requires(TimePlugin), configure)]
pub struct DeadlinePlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Send + Sync + 'static> DeadlinePlugin<T> {
    fn configure(&self, app: &mut App) {
        app.add_systems(First, fire::<T>.in_set(DeadlineSet::Fire))
            .add_systems(Last, sync::<T>.in_set(DeadlineSet::Sync));
    }
}

#[vmux_macro::system_set]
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
        Self::at(crate::ClockOps(clock).deadline(duration))
    }
}

pub struct DeadlineOps<'a, T: Send + Sync + 'static>(pub &'a Deadline<T>);

impl<T: Send + Sync + 'static> DeadlineOps<'_, T> {
    pub fn is_due(&self, clock: &Clock) -> bool {
        crate::ClockOps(clock).now() >= self.0.at
    }
}

pub struct DeadlineMut<'a, T: Send + Sync + 'static>(pub &'a mut Deadline<T>);

impl<T: Send + Sync + 'static> DeadlineMut<'_, T> {
    pub fn set(&mut self, at: Instant) {
        self.0.at = at;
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
            .map_or_else(Instant::now, |clock| crate::ClockOps(clock).now())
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
            due_at: None,
            marker: PhantomData,
        }
    }

    pub fn after(clock: &Clock, window: Duration) -> Self {
        Self {
            window,
            due_at: Some(crate::ClockOps(clock).deadline(window)),
            marker: PhantomData,
        }
    }
}

pub struct DebounceOps<'a, T: Send + Sync + 'static>(pub &'a Debounce<T>);

impl<T: Send + Sync + 'static> DebounceOps<'_, T> {
    pub fn is_due(&self, clock: &Clock) -> bool {
        self.0
            .due_at
            .is_some_and(|at| crate::ClockOps(clock).now() >= at)
    }
}

pub struct DebounceMut<'a, T: Send + Sync + 'static>(pub &'a mut Debounce<T>);

impl<T: Send + Sync + 'static> DebounceMut<'_, T> {
    pub fn reset(&mut self, clock: &Clock) {
        self.0.due_at = Some(crate::ClockOps(clock).deadline(self.0.window));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffPolicy {
    pub initial: Duration,
    pub max: Duration,
    pub max_attempts: Option<u32>,
}

impl BackoffPolicy {
    pub const fn exponential(initial: Duration, max: Duration) -> Self {
        Self {
            initial,
            max,
            max_attempts: None,
        }
    }

    pub const fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = Some(max_attempts);
        self
    }

    pub fn delay_for(&self, attempt: u32) -> Duration {
        if self.initial.is_zero() {
            return Duration::ZERO;
        }
        let cap = self.max.max(self.initial);
        let mut delay = self.initial;
        for _ in 0..attempt {
            if delay >= cap {
                return cap;
            }
            delay = delay.saturating_mul(2).min(cap);
        }
        delay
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
        let mut backoff = Self::new(policy);
        let _ = RetryBackoffMut(&mut backoff).record_failure(clock);
        backoff
    }
}

pub struct RetryBackoffOps<'a, T: Send + Sync + 'static>(pub &'a RetryBackoff<T>);

impl<T: Send + Sync + 'static> RetryBackoffOps<'_, T> {
    pub fn exhausted(&self) -> bool {
        self.0
            .policy
            .max_attempts
            .is_some_and(|limit| self.0.attempts >= limit)
    }

    pub fn next_delay(&self) -> Duration {
        self.0.policy.delay_for(self.0.attempts)
    }

    pub fn is_due(&self, clock: &Clock) -> bool {
        self.0
            .next_retry
            .is_some_and(|at| crate::ClockOps(clock).now() >= at)
    }
}

pub struct RetryBackoffMut<'a, T: Send + Sync + 'static>(pub &'a mut RetryBackoff<T>);

impl<T: Send + Sync + 'static> RetryBackoffMut<'_, T> {
    pub fn record_failure(&mut self, clock: &Clock) -> Option<Instant> {
        if RetryBackoffOps(self.0).exhausted() {
            self.0.next_retry = None;
            return None;
        }
        let delay = self.0.policy.delay_for(self.0.attempts);
        self.0.attempts = self.0.attempts.saturating_add(1);
        let at = crate::ClockOps(clock).deadline(delay);
        self.0.next_retry = Some(at);
        Some(at)
    }

    pub fn reset(&mut self) {
        self.0.attempts = 0;
        self.0.next_retry = None;
    }
}

fn register<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    let Some(deadline) = world.get::<Deadline<T>>(context.entity) else {
        return;
    };
    let at = deadline.at;
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| crate::ClockOps(clock).is_fake());
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).schedule(Key::deadline::<T>(context.entity), at, !is_fake);
    }
}

fn unregister<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).cancel(Key::deadline::<T>(context.entity));
    }
}

fn register_debounce<T: Send + Sync + 'static>(mut world: DeferredWorld, context: HookContext) {
    let now = world
        .get_resource::<Clock>()
        .map_or_else(Instant::now, |clock| crate::ClockOps(clock).now());
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| crate::ClockOps(clock).is_fake());
    let Some(mut debounce) = world.get_mut::<Debounce<T>>(context.entity) else {
        return;
    };
    let at = match debounce.due_at {
        Some(at) => at,
        None => {
            let at = now.checked_add(debounce.window).unwrap_or(now);
            debounce.due_at = Some(at);
            at
        }
    };
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).schedule(Key::debounce::<T>(context.entity), at, !is_fake);
    }
}

fn unregister_debounce<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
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
        .is_some_and(|clock| crate::ClockOps(clock).is_fake());
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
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
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).cancel(Key::retry::<T>(context.entity));
    }
}

fn fire<T: Send + Sync + 'static>(
    clock: Res<Clock>,
    scheduler: Res<DeadlineScheduler>,
    deadlines: Query<(Entity, &Deadline<T>)>,
    debounces: Query<(Entity, &Debounce<T>)>,
    mut retries: Query<(Entity, &mut RetryBackoff<T>)>,
    mut commands: Commands,
) {
    let now = crate::ClockOps(&clock).now();
    let ops = DeadlineSchedulerOps(&scheduler);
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
}

fn sync<T: Send + Sync + 'static>(
    clock: Res<Clock>,
    scheduler: Res<DeadlineScheduler>,
    deadlines: Query<(Entity, &Deadline<T>), Changed<Deadline<T>>>,
    mut debounces: Query<(Entity, &mut Debounce<T>), Changed<Debounce<T>>>,
    retries: Query<(Entity, &RetryBackoff<T>), Changed<RetryBackoff<T>>>,
) {
    let allow_worker = !crate::ClockOps(&clock).is_fake();
    let now = crate::ClockOps(&clock).now();
    let ops = DeadlineSchedulerOps(&scheduler);
    for (entity, deadline) in &deadlines {
        ops.schedule(Key::deadline::<T>(entity), deadline.at, allow_worker);
    }
    for (entity, mut debounce) in &mut debounces {
        let at = match debounce.due_at {
            Some(at) => at,
            None => {
                let at = now.checked_add(debounce.window).unwrap_or(now);
                debounce.due_at = Some(at);
                at
            }
        };
        ops.schedule(Key::debounce::<T>(entity), at, allow_worker);
    }
    for (entity, retry) in &retries {
        match retry.next_retry {
            Some(at) => ops.schedule(Key::retry::<T>(entity), at, allow_worker),
            None => ops.cancel(Key::retry::<T>(entity)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::task::{Wake, Waker};

    use bevy_ecs::system::RunSystemOnce;

    use crate::TimeWake;

    use super::*;

    struct Alpha;
    struct Beta;

    #[derive(Resource, Default)]
    struct Hits(Vec<Entity>);

    fn record_alpha(reached: On<DeadlineReached<Alpha>>, mut hits: ResMut<Hits>) {
        hits.0.push(reached.entity);
    }

    fn record_beta(reached: On<DeadlineReached<Beta>>, mut hits: ResMut<Hits>) {
        hits.0.push(reached.entity);
    }

    struct CountingWake {
        count: Arc<AtomicUsize>,
        notify: mpsc::SyncSender<()>,
    }

    impl Wake for CountingWake {
        fn wake(self: Arc<Self>) {
            self.count.fetch_add(1, Ordering::SeqCst);
            let _ = self.notify.try_send(());
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.count.fetch_add(1, Ordering::SeqCst);
            let _ = self.notify.try_send(());
        }
    }

    #[test]
    fn fake_clock_fires_deadlines_and_coalesces_earliest() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Hits>()
            .add_plugins((
                DeadlinePlugin::<Alpha>::default(),
                DeadlinePlugin::<Beta>::default(),
            ))
            .add_observer(record_alpha)
            .add_observer(record_beta);

        let late = app
            .world_mut()
            .spawn(Deadline::<Beta>::after(&clock, Duration::from_secs(10)))
            .id();
        let early = app
            .world_mut()
            .spawn(Deadline::<Alpha>::after(&clock, Duration::from_secs(3)))
            .id();

        let scheduler = app.world().resource::<DeadlineScheduler>();
        assert_eq!(DeadlineSchedulerOps(scheduler).pending_count(), 2);
        assert_eq!(
            DeadlineSchedulerOps(scheduler).earliest(),
            Some(crate::ClockOps(&clock).now() + Duration::from_secs(3))
        );

        crate::ClockOps(&clock).advance(Duration::from_secs(2));
        app.update();
        assert!(app.world().resource::<Hits>().0.is_empty());

        crate::ClockOps(&clock).advance(Duration::from_secs(1));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0, vec![early]);
        assert!(app.world().get::<Deadline<Alpha>>(early).is_none());
        assert_eq!(
            DeadlineSchedulerOps(app.world().resource::<DeadlineScheduler>()).pending_count(),
            1
        );
        assert_eq!(
            DeadlineSchedulerOps(app.world().resource::<DeadlineScheduler>()).earliest(),
            Some(crate::ClockOps(&clock).now() + Duration::from_secs(7))
        );

        crate::ClockOps(&clock).advance(Duration::from_secs(7));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0, vec![early, late]);
        assert_eq!(
            DeadlineSchedulerOps(app.world().resource::<DeadlineScheduler>()).pending_count(),
            0
        );
    }

    #[test]
    fn despawn_and_remove_cancel_pending_deadlines() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Hits>()
            .add_plugins(DeadlinePlugin::<Alpha>::default())
            .add_observer(record_alpha);

        let despawned = app
            .world_mut()
            .spawn(Deadline::<Alpha>::after(&clock, Duration::from_secs(5)))
            .id();
        let removed = app
            .world_mut()
            .spawn(Deadline::<Alpha>::after(&clock, Duration::from_secs(5)))
            .id();

        assert_eq!(
            DeadlineSchedulerOps(app.world().resource::<DeadlineScheduler>()).pending_count(),
            2
        );
        app.world_mut().despawn(despawned);
        app.world_mut()
            .entity_mut(removed)
            .remove::<Deadline<Alpha>>();
        assert_eq!(
            DeadlineSchedulerOps(app.world().resource::<DeadlineScheduler>()).pending_count(),
            0
        );

        crate::ClockOps(&clock).advance(Duration::from_secs(10));
        app.update();
        assert!(app.world().resource::<Hits>().0.is_empty());
    }

    #[test]
    fn debounce_resets_on_reinsert_and_in_place_reset() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Hits>()
            .add_plugins(DeadlinePlugin::<Alpha>::default())
            .add_observer(record_alpha);

        let entity = app
            .world_mut()
            .spawn(Debounce::<Alpha>::new(Duration::from_millis(500)))
            .id();
        app.update();

        crate::ClockOps(&clock).advance(Duration::from_millis(300));
        let mut debounce = app.world_mut().get_mut::<Debounce<Alpha>>(entity).unwrap();
        DebounceMut(&mut debounce).reset(&clock);
        app.update();

        crate::ClockOps(&clock).advance(Duration::from_millis(300));
        app.update();
        assert!(app.world().resource::<Hits>().0.is_empty());

        app.world_mut()
            .entity_mut(entity)
            .insert(Debounce::<Alpha>::new(Duration::from_millis(500)));
        crate::ClockOps(&clock).advance(Duration::from_millis(400));
        app.update();
        assert!(app.world().resource::<Hits>().0.is_empty());

        crate::ClockOps(&clock).advance(Duration::from_millis(100));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0, vec![entity]);
        assert!(app.world().get::<Debounce<Alpha>>(entity).is_none());
    }

    #[test]
    fn retry_backoff_doubles_caps_and_respects_max_attempts() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Hits>()
            .add_plugins(DeadlinePlugin::<Alpha>::default())
            .add_observer(record_alpha);

        let policy =
            BackoffPolicy::exponential(Duration::from_millis(100), Duration::from_millis(250))
                .with_max_attempts(3);
        let entity = app
            .world_mut()
            .spawn(RetryBackoff::<Alpha>::scheduled(policy, &clock))
            .id();

        assert_eq!(
            app.world()
                .get::<RetryBackoff<Alpha>>(entity)
                .unwrap()
                .attempts,
            1
        );
        crate::ClockOps(&clock).advance(Duration::from_millis(99));
        app.update();
        assert!(app.world().resource::<Hits>().0.is_empty());

        crate::ClockOps(&clock).advance(Duration::from_millis(1));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0.len(), 1);
        assert!(
            app.world()
                .get::<RetryBackoff<Alpha>>(entity)
                .unwrap()
                .next_retry
                .is_none()
        );

        let second = {
            let mut retry = app
                .world_mut()
                .get_mut::<RetryBackoff<Alpha>>(entity)
                .unwrap();
            RetryBackoffMut(&mut retry).record_failure(&clock)
        };
        assert_eq!(
            second,
            Some(crate::ClockOps(&clock).now() + Duration::from_millis(200))
        );
        crate::ClockOps(&clock).advance(Duration::from_millis(200));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0.len(), 2);

        let third = {
            let mut retry = app
                .world_mut()
                .get_mut::<RetryBackoff<Alpha>>(entity)
                .unwrap();
            RetryBackoffMut(&mut retry).record_failure(&clock)
        };
        assert_eq!(
            third,
            Some(crate::ClockOps(&clock).now() + Duration::from_millis(250))
        );
        crate::ClockOps(&clock).advance(Duration::from_millis(250));
        app.update();
        assert_eq!(app.world().resource::<Hits>().0.len(), 3);

        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Alpha>>(entity)
            .unwrap();
        assert!(RetryBackoffOps(&retry).exhausted());
        assert_eq!(RetryBackoffMut(&mut retry).record_failure(&clock), None);
        RetryBackoffMut(&mut retry).reset();
        assert_eq!(retry.attempts, 0);
        assert!(!RetryBackoffOps(&retry).exhausted());
    }

    #[test]
    fn real_scheduler_wakes_once_for_earliest_deadline_and_stops_cleanly_on_drop() {
        let mut app = App::new();
        let count = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::sync_channel(8);
        app.add_plugins(DeadlinePlugin::<Alpha>::default())
            .insert_resource(TimeWake(Waker::from(Arc::new(CountingWake {
                count: Arc::clone(&count),
                notify: tx,
            }))));

        app.update();

        let now = Instant::now();
        app.world_mut()
            .spawn(Deadline::<Alpha>::at(now + Duration::from_secs(30)));
        app.world_mut()
            .spawn(Deadline::<Alpha>::at(now + Duration::from_millis(20)));

        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        drop(app);
    }

    #[test]
    fn deadline_sync_arms_updates_shifted_due_and_clears_when_none() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins(DeadlinePlugin::<Alpha>::default());
        let entity = app.world_mut().spawn_empty().id();
        let first = crate::ClockOps(&clock).deadline(Duration::from_millis(100));
        let shifted = crate::ClockOps(&clock).deadline(Duration::from_millis(250));

        app.world_mut()
            .run_system_once(move |mut sync: DeadlineSync<Alpha>| {
                assert_eq!(sync.now(), first - Duration::from_millis(100));
                sync.sync(entity, Some(first));
            })
            .unwrap();
        assert_eq!(
            app.world().get::<Deadline<Alpha>>(entity).map(|d| d.at),
            Some(first)
        );

        app.world_mut()
            .run_system_once(move |mut sync: DeadlineSync<Alpha>| {
                sync.sync(entity, Some(shifted));
            })
            .unwrap();
        assert_eq!(
            app.world().get::<Deadline<Alpha>>(entity).map(|d| d.at),
            Some(shifted)
        );

        app.world_mut()
            .run_system_once(move |mut sync: DeadlineSync<Alpha>| {
                sync.sync(entity, None);
            })
            .unwrap();
        assert!(app.world().get::<Deadline<Alpha>>(entity).is_none());
    }
}
