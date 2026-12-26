use std::marker::PhantomData;

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use web_time::{Duration, Instant};

use crate::scheduler::{DeadlineSchedulerIndex, Key};
use crate::{
    BackoffPolicy, Clock, DeadlineScheduler, DeadlineSchedulerOps, Debounce, RetryBackoff,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottlePolicy {
    pub interval: Duration,
    pub leading: bool,
    pub trailing: bool,
}

impl ThrottlePolicy {
    pub const fn new(interval: Duration) -> Self {
        Self {
            interval,
            leading: true,
            trailing: true,
        }
    }

    pub const fn leading_only(interval: Duration) -> Self {
        Self {
            interval,
            leading: true,
            trailing: false,
        }
    }

    pub const fn trailing_only(interval: Duration) -> Self {
        Self {
            interval,
            leading: false,
            trailing: true,
        }
    }

    pub const fn with_leading(mut self, leading: bool) -> Self {
        self.leading = leading;
        self
    }

    pub const fn with_trailing(mut self, trailing: bool) -> Self {
        self.trailing = trailing;
        self
    }

    pub(crate) fn add_duration(now: Instant, duration: Duration) -> Instant {
        now.checked_add(duration)
            .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
            .unwrap_or(now)
    }

    pub fn evaluate(
        self,
        now: Instant,
        last_fired: &mut Option<Instant>,
        trailing_due: &mut Option<Instant>,
    ) -> ThrottleDecision {
        if self.interval.is_zero() {
            if self.leading || self.trailing {
                *last_fired = Some(now);
                *trailing_due = None;
                return ThrottleDecision::fire_now();
            }
            return ThrottleDecision::suppressed();
        }
        let in_cooldown =
            last_fired.filter(|last| now.saturating_duration_since(*last) < self.interval);
        if let Some(last) = in_cooldown {
            if self.trailing {
                let target = Self::add_duration(last, self.interval);
                let due = match *trailing_due {
                    Some(existing) => existing.min(target),
                    None => target,
                };
                *trailing_due = Some(due);
                return ThrottleDecision::scheduled(due);
            }
            return ThrottleDecision::suppressed();
        }
        if self.leading {
            *last_fired = Some(now);
            *trailing_due = None;
            ThrottleDecision::fire_now()
        } else if self.trailing {
            let due = *trailing_due.get_or_insert_with(|| Self::add_duration(now, self.interval));
            ThrottleDecision::scheduled(due)
        } else {
            ThrottleDecision::suppressed()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleDecision {
    fire_now: bool,
    trailing_at: Option<Instant>,
}

impl ThrottleDecision {
    pub const fn fire_now() -> Self {
        Self {
            fire_now: true,
            trailing_at: None,
        }
    }

    pub const fn scheduled(at: Instant) -> Self {
        Self {
            fire_now: false,
            trailing_at: Some(at),
        }
    }

    pub const fn suppressed() -> Self {
        Self {
            fire_now: false,
            trailing_at: None,
        }
    }

    pub const fn should_fire(self) -> bool {
        self.fire_now
    }

    pub const fn is_scheduled(self) -> bool {
        self.trailing_at.is_some()
    }

    pub const fn is_suppressed(self) -> bool {
        !self.fire_now && self.trailing_at.is_none()
    }

    pub const fn trailing_at(self) -> Option<Instant> {
        self.trailing_at
    }
}

#[derive(Component, Debug)]
#[component(on_insert = register::<T>, on_discard = unregister::<T>)]
pub struct Throttle<T: Send + Sync + 'static> {
    pub policy: ThrottlePolicy,
    pub last_fired: Option<Instant>,
    pub trailing_due: Option<Instant>,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Clone for Throttle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for Throttle<T> {}

impl<T: Send + Sync + 'static> PartialEq for Throttle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.policy == other.policy
            && self.last_fired == other.last_fired
            && self.trailing_due == other.trailing_due
    }
}

impl<T: Send + Sync + 'static> Eq for Throttle<T> {}

impl<T: Send + Sync + 'static> Throttle<T> {
    pub fn new(policy: ThrottlePolicy) -> Self {
        Self {
            policy,
            last_fired: None,
            trailing_due: None,
            marker: PhantomData,
        }
    }

    pub fn interval(interval: Duration) -> Self {
        Self::new(ThrottlePolicy::new(interval))
    }

    pub fn leading(interval: Duration) -> Self {
        Self::new(ThrottlePolicy::leading_only(interval))
    }

    pub fn trailing(interval: Duration) -> Self {
        Self::new(ThrottlePolicy::trailing_only(interval))
    }

    pub fn with_last_fired(mut self, at: Instant) -> Self {
        self.last_fired = Some(at);
        self
    }

    pub fn with_trailing_due(mut self, at: Instant) -> Self {
        self.trailing_due = Some(at);
        self
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub struct Pacer<'w, 's, T: Send + Sync + 'static> {
    clock: Option<Res<'w, Clock>>,
    throttles: Query<'w, 's, &'static mut Throttle<T>>,
    debounces: Query<'w, 's, &'static mut Debounce<T>>,
    retries: Query<'w, 's, &'static mut RetryBackoff<T>>,
    commands: Commands<'w, 's>,
}

impl<T: Send + Sync + 'static> Pacer<'_, '_, T> {
    pub fn now(&self) -> Instant {
        self.clock.as_deref().map_or_else(Instant::now, |c| c.now())
    }

    pub fn throttle(&mut self, entity: Entity, policy: ThrottlePolicy) -> ThrottleDecision {
        let now = self.now();
        if let Ok(mut state) = self.throttles.get_mut(entity) {
            state.policy = policy;
            let (mut last, mut trailing) = (state.last_fired, state.trailing_due);
            let decision = policy.evaluate(now, &mut last, &mut trailing);
            (state.last_fired, state.trailing_due) = (last, trailing);
            return decision;
        }
        let mut state = Throttle::<T>::new(policy);
        let decision = policy.evaluate(now, &mut state.last_fired, &mut state.trailing_due);
        self.commands.entity(entity).try_insert(state);
        decision
    }

    pub fn schedule_trailing(&mut self, entity: Entity, policy: ThrottlePolicy) -> Option<Instant> {
        let now = self.now();
        let due = policy
            .trailing
            .then(|| ThrottlePolicy::add_duration(now, policy.interval));
        if let Ok(mut state) = self.throttles.get_mut(entity) {
            (state.policy, state.last_fired, state.trailing_due) = (policy, Some(now), due);
        } else {
            let mut state = Throttle::<T>::new(policy).with_last_fired(now);
            state.trailing_due = due;
            self.commands.entity(entity).try_insert(state);
        }
        due
    }

    pub fn reset_throttle(&mut self, entity: Entity) {
        if let Ok(mut state) = self.throttles.get_mut(entity) {
            (state.last_fired, state.trailing_due) = (None, None);
        }
    }

    pub fn debounce(&mut self, entity: Entity, window: Duration) -> Instant {
        self.debounce_inner(entity, window, None)
    }

    pub fn debounce_with_max_wait(
        &mut self,
        entity: Entity,
        window: Duration,
        max_wait: Duration,
    ) -> Instant {
        self.debounce_inner(entity, window, Some(max_wait))
    }

    pub fn cancel_debounce(&mut self, entity: Entity) {
        self.commands.entity(entity).try_remove::<Debounce<T>>();
    }

    pub fn retry(&mut self, entity: Entity, policy: BackoffPolicy) -> Option<Instant> {
        let now = self.now();
        if let Ok(mut state) = self.retries.get_mut(entity) {
            state.policy = policy;
            state.next_retry = policy
                .next_delay(&mut state.attempts)
                .map(|d| ThrottlePolicy::add_duration(now, d));
            return state.next_retry;
        }
        let mut state = RetryBackoff::<T>::new(policy);
        state.next_retry = policy
            .next_delay(&mut state.attempts)
            .map(|d| ThrottlePolicy::add_duration(now, d));
        let due = state.next_retry;
        self.commands.entity(entity).try_insert(state);
        due
    }

    pub fn reset_retry(&mut self, entity: Entity) {
        if let Ok(mut state) = self.retries.get_mut(entity) {
            (state.attempts, state.next_retry) = (0, None);
        }
    }

    fn debounce_inner(
        &mut self,
        entity: Entity,
        window: Duration,
        max_wait: Option<Duration>,
    ) -> Instant {
        let now = self.now();
        let candidate = ThrottlePolicy::add_duration(now, window);
        let first = self
            .debounces
            .get(entity)
            .ok()
            .and_then(|d| d.first_at)
            .unwrap_or(now);
        let due = max_wait.map_or(candidate, |limit| {
            candidate.min(ThrottlePolicy::add_duration(first, limit))
        });
        if let Ok(mut state) = self.debounces.get_mut(entity) {
            (state.window, state.max_wait, state.first_at, state.due_at) =
                (window, max_wait, Some(first), Some(due));
            return due;
        }
        let mut state = Debounce::<T>::new(window);
        (state.max_wait, state.first_at, state.due_at) = (max_wait, Some(now), Some(due));
        self.commands.entity(entity).try_insert(state);
        due
    }
}

fn register<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    let Some(throttle) = world.get::<Throttle<T>>(context.entity) else {
        return;
    };
    let trailing = throttle.trailing_due;
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| clock.is_fake());
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        match trailing {
            Some(at) => DeadlineSchedulerOps(scheduler).schedule(
                Key::throttle::<T>(context.entity),
                at,
                !is_fake,
            ),
            None => DeadlineSchedulerOps(scheduler).cancel(Key::throttle::<T>(context.entity)),
        }
    }
}

fn unregister<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        DeadlineSchedulerOps(scheduler).cancel(Key::throttle::<T>(context.entity));
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::App;
    use bevy_ecs::system::RunSystemOnce;

    use crate::{DeadlinePlugin, DeadlineReached, TimePlugin};

    use super::*;

    struct Tag;

    #[derive(Resource, Default)]
    struct Fired(Vec<Instant>);

    fn record_fired(
        _trigger: On<DeadlineReached<Tag>>,
        clock: Res<Clock>,
        mut fired: ResMut<Fired>,
    ) {
        fired.0.push(clock.now());
    }

    fn setup_app(origin: Instant) -> (App, Clock, Entity) {
        let clock = Clock::fake_at(origin, 1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Fired>()
            .add_plugins((TimePlugin, DeadlinePlugin::<Tag>::default()))
            .add_observer(record_fired);
        let entity = app.world_mut().spawn_empty().id();
        (app, clock, entity)
    }

    #[test]
    fn throttle_leading_and_trailing_fires_immediately_then_coalesces_burst() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = ThrottlePolicy::new(Duration::from_millis(100));

        let d1 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d1.should_fire());
        assert_eq!(d1.trailing_at(), None);
        app.update();

        clock.advance(Duration::from_millis(30));
        let d2 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d2.is_scheduled());
        assert_eq!(d2.trailing_at(), Some(origin + Duration::from_millis(100)));

        clock.advance(Duration::from_millis(40));
        let d3 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert_eq!(d3, d2);
        app.update();
        assert!(app.world().resource::<Fired>().0.is_empty());
        assert_eq!(
            DeadlineSchedulerOps(
                app.world()
                    .iter_entities()
                    .find_map(|entity| entity.get::<DeadlineScheduler>())
                    .unwrap(),
            )
            .pending_count(),
            1
        );

        clock.advance(Duration::from_millis(30));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![origin + Duration::from_millis(100)]
        );
        assert_eq!(
            app.world().get::<Throttle<Tag>>(entity).unwrap().last_fired,
            Some(origin + Duration::from_millis(100))
        );
        assert_eq!(
            app.world()
                .get::<Throttle<Tag>>(entity)
                .unwrap()
                .trailing_due,
            None
        );

        clock.advance(Duration::from_millis(20));
        let d4 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert_eq!(d4.trailing_at(), Some(origin + Duration::from_millis(200)));
        app.update();

        clock.advance(Duration::from_millis(80));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![
                origin + Duration::from_millis(100),
                origin + Duration::from_millis(200)
            ]
        );
    }

    #[test]
    fn throttle_leading_only_suppresses_cooldown_without_scheduling() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = ThrottlePolicy::leading_only(Duration::from_millis(100));

        let d1 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d1.should_fire());
        app.update();

        clock.advance(Duration::from_millis(50));
        let d2 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d2.is_suppressed());
        assert_eq!(
            DeadlineSchedulerOps(
                app.world()
                    .iter_entities()
                    .find_map(|entity| entity.get::<DeadlineScheduler>())
                    .unwrap(),
            )
            .pending_count(),
            0
        );

        clock.advance(Duration::from_millis(50));
        let d3 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d3.should_fire());
        app.update();
        assert!(app.world().resource::<Fired>().0.is_empty());
    }

    #[test]
    fn throttle_trailing_only_schedules_first_burst_without_leading_edge() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = ThrottlePolicy::trailing_only(Duration::from_millis(100));

        let d1 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert!(d1.is_scheduled());
        assert_eq!(d1.trailing_at(), Some(origin + Duration::from_millis(100)));
        app.update();

        clock.advance(Duration::from_millis(50));
        let d2 = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.throttle(entity, policy))
            .unwrap();
        assert_eq!(d2.trailing_at(), Some(origin + Duration::from_millis(100)));

        clock.advance(Duration::from_millis(50));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![origin + Duration::from_millis(100)]
        );
    }

    #[test]
    fn pacer_debounce_with_max_wait_flushes_continuous_burst_at_ceiling() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let window = Duration::from_millis(400);
        let max_wait = Duration::from_millis(1_000);

        for step in 0..4 {
            let due = app
                .world_mut()
                .run_system_once(move |mut pacer: Pacer<Tag>| {
                    pacer.debounce_with_max_wait(entity, window, max_wait)
                })
                .unwrap();
            let expected =
                (origin + Duration::from_millis(step * 300) + window).min(origin + max_wait);
            assert_eq!(due, expected);
            app.update();
            if step < 3 {
                assert!(app.world().resource::<Fired>().0.is_empty());
                clock.advance(Duration::from_millis(300));
            }
        }

        clock.advance(Duration::from_millis(100));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![origin + Duration::from_millis(1_000)]
        );
        assert!(app.world().get::<Debounce<Tag>>(entity).is_none());
    }

    #[test]
    fn pacer_retry_backs_off_caps_and_resets() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy =
            BackoffPolicy::exponential(Duration::from_millis(100), Duration::from_millis(250))
                .with_max_attempts(3);

        let first = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.retry(entity, policy))
            .unwrap();
        assert_eq!(first, Some(origin + Duration::from_millis(100)));
        clock.advance(Duration::from_millis(100));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 1);

        let second = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.retry(entity, policy))
            .unwrap();
        assert_eq!(second, Some(origin + Duration::from_millis(300)));
        clock.advance(Duration::from_millis(200));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 2);

        let third = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.retry(entity, policy))
            .unwrap();
        assert_eq!(third, Some(origin + Duration::from_millis(550)));
        clock.advance(Duration::from_millis(250));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 3);

        let exhausted = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| pacer.retry(entity, policy))
            .unwrap();
        assert_eq!(exhausted, None);

        let reset_first = app
            .world_mut()
            .run_system_once(move |mut pacer: Pacer<Tag>| {
                pacer.reset_retry(entity);
                pacer.retry(entity, policy)
            })
            .unwrap();
        assert_eq!(reset_first, Some(origin + Duration::from_millis(650)));
    }
}
