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

fn deadline_scheduler(app: &App) -> &DeadlineScheduler {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<DeadlineScheduler>())
        .expect("deadline scheduler entity")
}

#[test]
fn fake_clock_fires_deadlines_and_coalesces_earliest() {
    let clock = Clock::fake(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((
            TimePlugin,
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

    let scheduler = deadline_scheduler(&app);
    assert_eq!(DeadlineSchedulerOps(scheduler).pending_count(), 2);
    assert_eq!(
        DeadlineSchedulerOps(scheduler).earliest(),
        Some(clock.now() + Duration::from_secs(3))
    );

    clock.advance(Duration::from_secs(2));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    clock.advance(Duration::from_secs(1));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![early]);
    assert!(app.world().get::<Deadline<Alpha>>(early).is_none());
    assert_eq!(
        DeadlineSchedulerOps(deadline_scheduler(&app)).pending_count(),
        1
    );
    assert_eq!(
        DeadlineSchedulerOps(deadline_scheduler(&app)).earliest(),
        Some(clock.now() + Duration::from_secs(7))
    );

    clock.advance(Duration::from_secs(7));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![early, late]);
    assert_eq!(
        DeadlineSchedulerOps(deadline_scheduler(&app)).pending_count(),
        0
    );
}

#[test]
fn despawn_and_remove_cancel_pending_deadlines() {
    let clock = Clock::fake(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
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
        DeadlineSchedulerOps(deadline_scheduler(&app)).pending_count(),
        2
    );
    app.world_mut().despawn(despawned);
    app.world_mut()
        .entity_mut(removed)
        .remove::<Deadline<Alpha>>();
    assert_eq!(
        DeadlineSchedulerOps(deadline_scheduler(&app)).pending_count(),
        0
    );

    clock.advance(Duration::from_secs(10));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());
}

#[test]
fn debounce_resets_on_reinsert_and_in_place_reset() {
    let clock = Clock::fake(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let entity = app
        .world_mut()
        .spawn(Debounce::<Alpha>::new(Duration::from_millis(500)))
        .id();
    app.update();

    clock.advance(Duration::from_millis(300));
    let mut debounce = app.world_mut().get_mut::<Debounce<Alpha>>(entity).unwrap();
    let window = debounce.window;
    debounce.due_at = Some(clock.deadline(window));
    app.update();

    clock.advance(Duration::from_millis(300));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    app.world_mut()
        .entity_mut(entity)
        .insert(Debounce::<Alpha>::new(Duration::from_millis(500)));
    clock.advance(Duration::from_millis(400));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    clock.advance(Duration::from_millis(100));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![entity]);
    assert!(app.world().get::<Debounce<Alpha>>(entity).is_none());
}

#[test]
fn debounce_with_max_wait_caps_due_at_ceiling() {
    let origin = Instant::now();
    let clock = Clock::fake_at(origin, 1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let entity = app
        .world_mut()
        .spawn(
            Debounce::<Alpha>::after(&clock, Duration::from_millis(500))
                .with_max_wait(Duration::from_millis(300)),
        )
        .id();
    assert_eq!(
        app.world().get::<Debounce<Alpha>>(entity).unwrap().due_at,
        Some(origin + Duration::from_millis(300))
    );

    clock.advance(Duration::from_millis(299));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    clock.advance(Duration::from_millis(1));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![entity]);
}

#[test]
fn retry_backoff_doubles_caps_and_respects_max_attempts() {
    let clock = Clock::fake(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let policy = BackoffPolicy::exponential(Duration::from_millis(100), Duration::from_millis(250))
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
    clock.advance(Duration::from_millis(99));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    clock.advance(Duration::from_millis(1));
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
        *retry = retry.with_failure(&clock);
        retry.next_retry
    };
    assert_eq!(second, Some(clock.now() + Duration::from_millis(200)));
    clock.advance(Duration::from_millis(200));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0.len(), 2);

    let third = {
        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Alpha>>(entity)
            .unwrap();
        *retry = retry.with_failure(&clock);
        retry.next_retry
    };
    assert_eq!(third, Some(clock.now() + Duration::from_millis(250)));
    clock.advance(Duration::from_millis(250));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0.len(), 3);

    let mut retry = app
        .world_mut()
        .get_mut::<RetryBackoff<Alpha>>(entity)
        .unwrap();
    assert!(retry.policy.exhausted(retry.attempts));
    *retry = retry.with_failure(&clock);
    assert_eq!(retry.next_retry, None);
    *retry = retry.reset_state();
    assert_eq!(retry.attempts, 0);
    assert!(!retry.policy.exhausted(retry.attempts));
}

#[test]
fn backoff_policy_next_delay_reset_and_deterministic_jitter() {
    let policy = BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(30));
    let mut attempts = 0;
    let seq: Vec<u64> = (0..8)
        .map(|_| policy.next_delay(&mut attempts).unwrap().as_secs())
        .collect();
    assert_eq!(seq, vec![1, 2, 4, 8, 16, 30, 30, 30]);
    policy.reset(&mut attempts);
    assert_eq!(attempts, 0);
    assert_eq!(
        policy.next_delay(&mut attempts),
        Some(Duration::from_secs(1))
    );

    let jittered =
        BackoffPolicy::exponential(Duration::from_millis(1_000), Duration::from_millis(4_000))
            .with_jitter_bps(2_500);
    let a = jittered.delay_for_seeded(1, 42);
    let b = jittered.delay_for_seeded(1, 42);
    let c = jittered.delay_for_seeded(1, 99);
    assert_eq!(a, b);
    assert_ne!(a, c);
    for seed in 0..32_u64 {
        let d0 = jittered.delay_for_seeded(0, seed);
        assert!(d0 >= Duration::from_millis(750) && d0 <= Duration::from_millis(1_250));
        let capped = jittered.delay_for_seeded(5, seed);
        assert!(capped >= Duration::from_millis(3_000) && capped <= Duration::from_millis(4_000));
    }
}

#[test]
fn real_scheduler_wakes_once_for_earliest_deadline_and_stops_cleanly_on_drop() {
    let mut app = App::new();
    let count = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::sync_channel(8);
    app.add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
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
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()));
    let entity = app.world_mut().spawn_empty().id();
    let first = clock.deadline(Duration::from_millis(100));
    let shifted = clock.deadline(Duration::from_millis(250));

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
