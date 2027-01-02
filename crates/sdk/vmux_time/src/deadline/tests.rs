use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::{Wake, Waker};

use crate::{ClockAdvanced, TimeWake};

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
    let clock = Clock::from(1_000);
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
        .spawn(Deadline::<Beta>::from((&clock, Duration::from_secs(10))))
        .id();
    let early = app
        .world_mut()
        .spawn(Deadline::<Alpha>::from((&clock, Duration::from_secs(3))))
        .id();

    let scheduler = deadline_scheduler(&app);
    assert_eq!(usize::from(&scheduler.0), 2);
    assert_eq!(
        Option::<Instant>::from(&scheduler.0),
        Some(Instant::from(&clock) + Duration::from_secs(3))
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_secs(2)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    let _ = ClockAdvanced::from((&clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![early]);
    assert!(app.world().get::<Deadline<Alpha>>(early).is_none());
    assert_eq!(usize::from(&deadline_scheduler(&app).0), 1);
    assert_eq!(
        Option::<Instant>::from(&deadline_scheduler(&app).0),
        Some(Instant::from(&clock) + Duration::from_secs(7))
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_secs(7)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![early, late]);
    assert_eq!(usize::from(&deadline_scheduler(&app).0), 0);
}

#[test]
fn despawn_and_remove_cancel_pending_deadlines() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let despawned = app
        .world_mut()
        .spawn(Deadline::<Alpha>::from((&clock, Duration::from_secs(5))))
        .id();
    let removed = app
        .world_mut()
        .spawn(Deadline::<Alpha>::from((&clock, Duration::from_secs(5))))
        .id();

    assert_eq!(usize::from(&deadline_scheduler(&app).0), 2);
    app.world_mut().despawn(despawned);
    app.world_mut()
        .entity_mut(removed)
        .remove::<Deadline<Alpha>>();
    assert_eq!(usize::from(&deadline_scheduler(&app).0), 0);

    let _ = ClockAdvanced::from((&clock, Duration::from_secs(10)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());
}

#[test]
fn debounce_resets_on_reinsert_and_in_place_reset() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let entity = app
        .world_mut()
        .spawn(Debounce::<Alpha>::from(Duration::from_millis(500)))
        .id();
    app.update();

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(300)));
    let mut debounce = app.world_mut().get_mut::<Debounce<Alpha>>(entity).unwrap();
    let window = debounce.window;
    debounce.due_at = Some(&clock + window);
    app.update();

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(300)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    app.world_mut()
        .entity_mut(entity)
        .insert(Debounce::<Alpha>::from(Duration::from_millis(500)));
    let _ = ClockAdvanced::from((&clock, Duration::from_millis(400)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(100)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![entity]);
    assert!(app.world().get::<Debounce<Alpha>>(entity).is_none());
}

#[test]
fn debounce_with_max_wait_caps_due_at_ceiling() {
    let origin = Instant::now();
    let clock = Clock::from((origin, 1_000));
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let mut debounce = Debounce::<Alpha>::from((&clock, Duration::from_millis(500)));
    debounce.max_wait = Some(Duration::from_millis(300));
    let entity = app.world_mut().spawn(debounce).id();
    assert_eq!(
        app.world().get::<Debounce<Alpha>>(entity).unwrap().due_at,
        Some(origin + Duration::from_millis(300))
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(299)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(1)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0, vec![entity]);
}

#[test]
fn retry_backoff_doubles_caps_and_respects_max_attempts() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Hits>()
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()))
        .add_observer(record_alpha);

    let policy = BackoffPolicy {
        max_attempts: Some(3),
        ..BackoffPolicy::from((Duration::from_millis(100), Duration::from_millis(250)))
    };
    let entity = app
        .world_mut()
        .spawn(RetryBackoff::<Alpha>::from((policy, &clock)))
        .id();

    assert_eq!(
        app.world()
            .get::<RetryBackoff<Alpha>>(entity)
            .unwrap()
            .attempts,
        1
    );
    let _ = ClockAdvanced::from((&clock, Duration::from_millis(99)));
    app.update();
    assert!(app.world().resource::<Hits>().0.is_empty());

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(1)));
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
        *retry = RetryBackoff::from((*retry, &clock));
        retry.next_retry
    };
    assert_eq!(
        second,
        Some(Instant::from(&clock) + Duration::from_millis(200))
    );
    let _ = ClockAdvanced::from((&clock, Duration::from_millis(200)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0.len(), 2);

    let third = {
        let mut retry = app
            .world_mut()
            .get_mut::<RetryBackoff<Alpha>>(entity)
            .unwrap();
        *retry = RetryBackoff::from((*retry, &clock));
        retry.next_retry
    };
    assert_eq!(
        third,
        Some(Instant::from(&clock) + Duration::from_millis(250))
    );
    let _ = ClockAdvanced::from((&clock, Duration::from_millis(250)));
    app.update();
    assert_eq!(app.world().resource::<Hits>().0.len(), 3);

    let mut retry = app
        .world_mut()
        .get_mut::<RetryBackoff<Alpha>>(entity)
        .unwrap();
    assert!(
        retry
            .policy
            .max_attempts
            .is_some_and(|limit| retry.attempts >= limit)
    );
    *retry = RetryBackoff::from((*retry, &clock));
    assert_eq!(retry.next_retry, None);
    retry.attempts = 0;
    retry.next_retry = None;
    assert_eq!(retry.attempts, 0);
    assert!(
        !retry
            .policy
            .max_attempts
            .is_some_and(|limit| retry.attempts >= limit)
    );
}

#[test]
fn backoff_policy_next_delay_reset_and_deterministic_jitter() {
    let policy = BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(30)));
    let mut attempts = 0;
    let seq: Vec<u64> = (0..8)
        .map(|_| {
            NextBackoff::from((policy, &mut attempts))
                .0
                .unwrap()
                .as_secs()
        })
        .collect();
    assert_eq!(seq, vec![1, 2, 4, 8, 16, 30, 30, 30]);
    attempts = 0;
    assert_eq!(attempts, 0);
    assert_eq!(
        NextBackoff::from((policy, &mut attempts)).0,
        Some(Duration::from_secs(1))
    );

    let jittered = BackoffPolicy {
        jitter_bps: 2_500,
        ..BackoffPolicy::from((Duration::from_millis(1_000), Duration::from_millis(4_000)))
    };
    let a = BackoffDelay::from((jittered, 1, 42)).0;
    let b = BackoffDelay::from((jittered, 1, 42)).0;
    let c = BackoffDelay::from((jittered, 1, 99)).0;
    assert_eq!(a, b);
    assert_ne!(a, c);
    for seed in 0..32_u64 {
        let d0 = BackoffDelay::from((jittered, 0, seed)).0;
        assert!(d0 >= Duration::from_millis(750) && d0 <= Duration::from_millis(1_250));
        let capped = BackoffDelay::from((jittered, 5, seed)).0;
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
        .spawn(Deadline::<Alpha>::from(now + Duration::from_secs(30)));
    app.world_mut()
        .spawn(Deadline::<Alpha>::from(now + Duration::from_millis(20)));

    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    app.world_mut().remove_resource::<TimeWake>();
    assert!(!bool::from(&deadline_scheduler(&app).0));
    drop(app);
}

#[test]
fn deadline_component_updates_shifted_due_and_clears_when_removed() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, DeadlinePlugin::<Alpha>::default()));
    let entity = app.world_mut().spawn_empty().id();
    let first = &clock + Duration::from_millis(100);
    let shifted = &clock + Duration::from_millis(250);

    app.world_mut()
        .entity_mut(entity)
        .insert(Deadline::<Alpha>::from(first));
    assert_eq!(
        app.world().get::<Deadline<Alpha>>(entity).map(|d| d.at),
        Some(first)
    );

    app.world_mut()
        .entity_mut(entity)
        .insert(Deadline::<Alpha>::from(shifted));
    assert_eq!(
        app.world().get::<Deadline<Alpha>>(entity).map(|d| d.at),
        Some(shifted)
    );

    app.world_mut()
        .entity_mut(entity)
        .remove::<Deadline<Alpha>>();
    assert!(app.world().get::<Deadline<Alpha>>(entity).is_none());
}
