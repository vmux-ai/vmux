use std::any::TypeId;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

use crate::scheduler::{DeadlineSchedulerIndex, Key, ScheduleUpdate, Slot};
use crate::{Clock, DeadlineScheduler, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottlePolicy {
    pub interval: Duration,
    pub leading: bool,
    pub trailing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleDecision {
    pub fire_now: bool,
    pub trailing_at: Option<Instant>,
}

impl
    From<(
        ThrottlePolicy,
        Instant,
        &mut Option<Instant>,
        &mut Option<Instant>,
    )> for ThrottleDecision
{
    fn from(
        (policy, now, last_fired, trailing_due): (
            ThrottlePolicy,
            Instant,
            &mut Option<Instant>,
            &mut Option<Instant>,
        ),
    ) -> Self {
        if policy.interval.is_zero() {
            if policy.leading || policy.trailing {
                *last_fired = Some(now);
                *trailing_due = None;
                return Self {
                    fire_now: true,
                    trailing_at: None,
                };
            }
            return Self {
                fire_now: false,
                trailing_at: None,
            };
        }
        let in_cooldown =
            last_fired.filter(|last| now.saturating_duration_since(*last) < policy.interval);
        if let Some(last) = in_cooldown {
            if policy.trailing {
                let target = last
                    .checked_add(policy.interval)
                    .or_else(|| last.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                    .unwrap_or(last);
                let due = match *trailing_due {
                    Some(existing) => existing.min(target),
                    None => target,
                };
                *trailing_due = Some(due);
                return Self {
                    fire_now: false,
                    trailing_at: Some(due),
                };
            }
            return Self {
                fire_now: false,
                trailing_at: None,
            };
        }
        if policy.leading {
            *last_fired = Some(now);
            *trailing_due = None;
            Self {
                fire_now: true,
                trailing_at: None,
            }
        } else if policy.trailing {
            let due = *trailing_due.get_or_insert_with(|| {
                now.checked_add(policy.interval)
                    .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                    .unwrap_or(now)
            });
            Self {
                fire_now: false,
                trailing_at: Some(due),
            }
        } else {
            Self {
                fire_now: false,
                trailing_at: None,
            }
        }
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

impl<T: Send + Sync + 'static> From<ThrottlePolicy> for Throttle<T> {
    fn from(policy: ThrottlePolicy) -> Self {
        Self {
            policy,
            last_fired: None,
            trailing_due: None,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static>
    From<(
        &mut Query<'_, '_, &mut Throttle<T>>,
        &mut Commands<'_, '_>,
        Entity,
        ThrottlePolicy,
        Instant,
    )> for ThrottleDecision
{
    fn from(
        (throttles, commands, entity, policy, now): (
            &mut Query<'_, '_, &mut Throttle<T>>,
            &mut Commands<'_, '_>,
            Entity,
            ThrottlePolicy,
            Instant,
        ),
    ) -> Self {
        if let Ok(mut state) = throttles.get_mut(entity) {
            state.policy = policy;
            let (mut last, mut trailing) = (state.last_fired, state.trailing_due);
            let decision = Self::from((policy, now, &mut last, &mut trailing));
            (state.last_fired, state.trailing_due) = (last, trailing);
            return decision;
        }
        let mut state = Throttle::<T>::from(policy);
        let decision = Self::from((policy, now, &mut state.last_fired, &mut state.trailing_due));
        commands.entity(entity).try_insert(state);
        decision
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrailingThrottle(pub Option<Instant>);

impl<T: Send + Sync + 'static>
    From<(
        &mut Query<'_, '_, &mut Throttle<T>>,
        &mut Commands<'_, '_>,
        Entity,
        ThrottlePolicy,
        Instant,
    )> for TrailingThrottle
{
    fn from(
        (throttles, commands, entity, policy, now): (
            &mut Query<'_, '_, &mut Throttle<T>>,
            &mut Commands<'_, '_>,
            Entity,
            ThrottlePolicy,
            Instant,
        ),
    ) -> Self {
        let due = policy.trailing.then(|| {
            now.checked_add(policy.interval)
                .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                .unwrap_or(now)
        });
        if let Ok(mut state) = throttles.get_mut(entity) {
            (state.policy, state.last_fired, state.trailing_due) = (policy, Some(now), due);
        } else {
            let mut state = Throttle::<T>::from(policy);
            state.last_fired = Some(now);
            state.trailing_due = due;
            commands.entity(entity).try_insert(state);
        }
        Self(due)
    }
}

fn register<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    let Some(throttle) = world.get::<Throttle<T>>(context.entity) else {
        return;
    };
    let trailing = throttle.trailing_due;
    let is_fake = world.get_resource::<Clock>().is_some_and(bool::from);
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let key = Key {
            entity: context.entity,
            kind: TypeId::of::<T>(),
            slot: Slot::Throttle,
        };
        match trailing {
            Some(at) => {
                let _ = ScheduleUpdate::from((&scheduler.0, key, at, !is_fake));
            }
            None => {
                let _ = ScheduleUpdate::from((&scheduler.0, key));
            }
        }
    }
}

fn unregister<T: Send + Sync + 'static>(world: DeferredWorld, context: HookContext) {
    if let Some(scheduler) = world
        .get_resource::<DeadlineSchedulerIndex>()
        .and_then(|index| world.get::<DeadlineScheduler>(index.0))
    {
        let _ = ScheduleUpdate::from((
            &scheduler.0,
            Key {
                entity: context.entity,
                kind: TypeId::of::<T>(),
                slot: Slot::Throttle,
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::App;
    use bevy_ecs::system::RunSystemOnce;

    use crate::{
        BackoffPolicy, ClockAdvanced, DeadlinePlugin, DeadlineReached, Debounce, RetryBackoff,
        TimePlugin,
    };

    use super::*;

    struct Tag;

    #[derive(Resource, Default)]
    struct Fired(Vec<Instant>);

    fn record_fired(
        _trigger: On<DeadlineReached<Tag>>,
        clock: Res<Clock>,
        mut fired: ResMut<Fired>,
    ) {
        fired.0.push(Instant::from(&*clock));
    }

    fn setup_app(origin: Instant) -> (App, Clock, Entity) {
        let clock = Clock::from((origin, 1_000));
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .init_resource::<Fired>()
            .add_plugins((TimePlugin, DeadlinePlugin::<Tag>::default()))
            .add_observer(record_fired);
        let entity = app.world_mut().spawn_empty().id();
        (app, clock, entity)
    }

    fn run_throttle(app: &mut App, entity: Entity, policy: ThrottlePolicy) -> ThrottleDecision {
        app.world_mut()
            .run_system_once(
                move |clock: Res<Clock>,
                      mut throttles: Query<&mut Throttle<Tag>>,
                      mut commands: Commands| {
                    ThrottleDecision::from((
                        &mut throttles,
                        &mut commands,
                        entity,
                        policy,
                        Instant::from(&*clock),
                    ))
                },
            )
            .unwrap()
    }

    #[test]
    fn throttle_leading_and_trailing_fires_immediately_then_coalesces_burst() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = ThrottlePolicy {
            interval: Duration::from_millis(100),
            leading: true,
            trailing: true,
        };

        let d1 = run_throttle(&mut app, entity, policy);
        assert!(d1.fire_now);
        assert_eq!(d1.trailing_at, None);
        app.update();

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(30)));
        let d2 = run_throttle(&mut app, entity, policy);
        assert!(d2.trailing_at.is_some());
        assert_eq!(d2.trailing_at, Some(origin + Duration::from_millis(100)));

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(40)));
        let d3 = run_throttle(&mut app, entity, policy);
        assert_eq!(d3, d2);
        app.update();
        assert!(app.world().resource::<Fired>().0.is_empty());
        assert_eq!(
            usize::from(
                &app.world()
                    .iter_entities()
                    .find_map(|entity| entity.get::<DeadlineScheduler>())
                    .unwrap()
                    .0
            ),
            1
        );

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(30)));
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

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(20)));
        let d4 = run_throttle(&mut app, entity, policy);
        assert_eq!(d4.trailing_at, Some(origin + Duration::from_millis(200)));
        app.update();

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(80)));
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
        let policy = ThrottlePolicy {
            interval: Duration::from_millis(100),
            leading: true,
            trailing: false,
        };

        let d1 = run_throttle(&mut app, entity, policy);
        assert!(d1.fire_now);
        app.update();

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(50)));
        let d2 = run_throttle(&mut app, entity, policy);
        assert!(!d2.fire_now && d2.trailing_at.is_none());
        assert_eq!(
            usize::from(
                &app.world()
                    .iter_entities()
                    .find_map(|entity| entity.get::<DeadlineScheduler>())
                    .unwrap()
                    .0
            ),
            0
        );

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(50)));
        let d3 = run_throttle(&mut app, entity, policy);
        assert!(d3.fire_now);
        app.update();
        assert!(app.world().resource::<Fired>().0.is_empty());
    }

    #[test]
    fn throttle_trailing_only_schedules_first_burst_without_leading_edge() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = ThrottlePolicy {
            interval: Duration::from_millis(100),
            leading: false,
            trailing: true,
        };

        let d1 = run_throttle(&mut app, entity, policy);
        assert!(d1.trailing_at.is_some());
        assert_eq!(d1.trailing_at, Some(origin + Duration::from_millis(100)));
        app.update();

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(50)));
        let d2 = run_throttle(&mut app, entity, policy);
        assert_eq!(d2.trailing_at, Some(origin + Duration::from_millis(100)));

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(50)));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![origin + Duration::from_millis(100)]
        );
    }

    #[test]
    fn debounce_with_max_wait_flushes_continuous_burst_at_ceiling() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let window = Duration::from_millis(400);
        let max_wait = Duration::from_millis(1_000);

        for step in 0..4 {
            let now = Instant::from(&clock);
            let candidate = now + window;
            let first = app
                .world()
                .get::<Debounce<Tag>>(entity)
                .and_then(|d| d.first_at)
                .unwrap_or(now);
            let due = candidate.min(first + max_wait);
            if let Some(mut state) = app.world_mut().get_mut::<Debounce<Tag>>(entity) {
                (state.window, state.max_wait, state.first_at, state.due_at) =
                    (window, Some(max_wait), Some(first), Some(due));
            } else {
                let mut debounce = Debounce::<Tag>::from((&clock, window));
                debounce.max_wait = Some(max_wait);
                app.world_mut().entity_mut(entity).insert(debounce);
            }
            let expected =
                (origin + Duration::from_millis(step * 300) + window).min(origin + max_wait);
            assert_eq!(due, expected);
            app.update();
            if step < 3 {
                assert!(app.world().resource::<Fired>().0.is_empty());
                let _ = ClockAdvanced::from((&clock, Duration::from_millis(300)));
            }
        }

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(100)));
        app.update();
        assert_eq!(
            app.world().resource::<Fired>().0,
            vec![origin + Duration::from_millis(1_000)]
        );
        assert!(app.world().get::<Debounce<Tag>>(entity).is_none());
    }

    #[test]
    fn retry_backs_off_caps_and_resets() {
        let origin = Instant::now();
        let (mut app, clock, entity) = setup_app(origin);
        let policy = BackoffPolicy {
            max_attempts: Some(3),
            ..BackoffPolicy::from((Duration::from_millis(100), Duration::from_millis(250)))
        };

        app.world_mut()
            .entity_mut(entity)
            .insert(RetryBackoff::<Tag>::from((policy, &clock)));
        assert_eq!(
            app.world()
                .get::<RetryBackoff<Tag>>(entity)
                .unwrap()
                .next_retry,
            Some(origin + Duration::from_millis(100))
        );
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(100)));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 1);

        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Tag>>(entity)
            .unwrap();
        *retry = RetryBackoff::from((*retry, &clock));
        assert_eq!(retry.next_retry, Some(origin + Duration::from_millis(300)));
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(200)));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 2);

        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Tag>>(entity)
            .unwrap();
        *retry = RetryBackoff::from((*retry, &clock));
        assert_eq!(retry.next_retry, Some(origin + Duration::from_millis(550)));
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(250)));
        app.update();
        assert_eq!(app.world().resource::<Fired>().0.len(), 3);

        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Tag>>(entity)
            .unwrap();
        *retry = RetryBackoff::from((*retry, &clock));
        assert_eq!(retry.next_retry, None);

        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Tag>>(entity)
            .unwrap();
        retry.attempts = 0;
        retry.next_retry = None;
        *retry = RetryBackoff::from((*retry, &clock));
        assert_eq!(retry.next_retry, Some(origin + Duration::from_millis(650)));
    }
}
