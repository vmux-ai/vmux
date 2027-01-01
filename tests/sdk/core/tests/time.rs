use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::time::{
    BackoffPolicy, Clock, ClockAdvanced, Deadline, DeadlinePlugin, DeadlineReached, Debounce,
    Instant, RateLimitBucketCount, RateLimitDecision, RateLimitPlugin, RateLimitPolicy,
    RateLimiter, RetryBackoff, TimeWake,
};
use vmux_app::ecs::{
    ArchiveRequest, ArchivedAt, CreatedAt, ExpiresAt, JobWake, Touch, UnarchiveRequest, UpdatedAt,
};
use vmux_app::job::JobsPlugin;

struct Refresh;
struct Autosave;
struct Reconnect;

#[derive(Resource, Default)]
struct Fired {
    refresh: Vec<Entity>,
    autosave: Vec<Entity>,
    reconnect: Vec<Entity>,
}

fn on_refresh(reached: On<DeadlineReached<Refresh>>, mut fired: ResMut<Fired>) {
    fired.refresh.push(reached.entity);
}

fn on_autosave(reached: On<DeadlineReached<Autosave>>, mut fired: ResMut<Fired>) {
    fired.autosave.push(reached.entity);
}

fn on_reconnect(reached: On<DeadlineReached<Reconnect>>, mut fired: ResMut<Fired>) {
    fired.reconnect.push(reached.entity);
}

struct WakeCounter {
    count: Arc<AtomicUsize>,
    tx: mpsc::SyncSender<()>,
}

impl Wake for WakeCounter {
    fn wake(self: Arc<Self>) {
        self.count.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.count.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.try_send(());
    }
}

#[test]
fn clock_deadlines_debounce_retry_and_timestamps_work_deterministically_through_vmux_app() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<Fired>()
        .add_plugins((
            VmuxEcsPlugin,
            JobsPlugin,
            DeadlinePlugin::<Refresh>::default(),
            DeadlinePlugin::<Autosave>::default(),
            DeadlinePlugin::<Reconnect>::default(),
        ))
        .add_observer(on_refresh)
        .add_observer(on_autosave)
        .add_observer(on_reconnect);

    let root = app.world_mut().spawn(CreatedAt::default()).id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(root),
            CreatedAt::default(),
            Deadline::<Refresh>::from((&clock, Duration::from_secs(2))),
            Debounce::<Autosave>::from(Duration::from_secs(3)),
            RetryBackoff::<Reconnect>::from((
                BackoffPolicy {
                    max_attempts: Some(3),
                    ..BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(3)))
                },
                &clock,
            )),
            ExpiresAt::from((&clock, Duration::from_secs(10))),
        ))
        .id();
    assert_eq!(
        app.world().get::<CreatedAt>(root),
        Some(&CreatedAt(1_700_000_000_000))
    );
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<Fired>().reconnect, vec![child]);
    assert!(app.world().resource::<Fired>().refresh.is_empty());
    assert!(app.world().resource::<Fired>().autosave.is_empty());

    let mut retry = app
        .world_mut()
        .get_mut::<RetryBackoff<Reconnect>>(child)
        .unwrap();
    *retry = RetryBackoff::from((*retry, &clock));
    let mut debounce = app
        .world_mut()
        .get_mut::<Debounce<Autosave>>(child)
        .unwrap();
    debounce.due_at = Some(&*clock + debounce.window);
    app.world_mut().trigger(Touch {
        entity: child,
        propagate: true,
    });
    app.world_mut().trigger(ArchiveRequest { entity: child });
    app.update();

    assert_eq!(
        app.world().get::<UpdatedAt>(root),
        Some(&UpdatedAt(1_700_000_001_000))
    );
    assert_eq!(
        app.world().get::<ArchivedAt>(child),
        Some(&ArchivedAt(1_700_000_001_000))
    );
    app.world_mut().trigger(UnarchiveRequest { entity: child });
    app.update();
    assert!(app.world().get::<ArchivedAt>(child).is_none());

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<Fired>().refresh, vec![child]);
    assert!(app.world().resource::<Fired>().autosave.is_empty());
    assert_eq!(app.world().resource::<Fired>().reconnect.len(), 1);

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<Fired>().reconnect.len(), 2);
    assert!(app.world().resource::<Fired>().autosave.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<Fired>().autosave, vec![child]);

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(6)));
    app.update();
    assert!(app.world().get_entity(child).is_err());
    assert!(app.world().get_entity(root).is_ok());
}

#[test]
fn job_wake_automatically_wires_time_wake_for_coalesced_deadlines() {
    let mut app = App::new();
    app.add_plugins((
        VmuxEcsPlugin,
        JobsPlugin,
        DeadlinePlugin::<Refresh>::default(),
    ));
    let count = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::sync_channel(4);
    app.insert_resource(JobWake(Waker::from(Arc::new(WakeCounter {
        count: Arc::clone(&count),
        tx,
    }))));
    app.update();
    assert!(app.world().contains_resource::<TimeWake>());

    let clock = app.world().resource::<Clock>().clone();
    app.world_mut()
        .spawn(Deadline::<Refresh>::from((&clock, Duration::from_secs(20))));
    app.world_mut().spawn(Deadline::<Refresh>::from((&clock, Duration::from_millis(20))));

    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn rate_limiter_works_deterministically_with_fake_clock_through_vmux_app() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone()).add_plugins((
        VmuxEcsPlugin,
        RateLimitPlugin::<String>::default(),
        RateLimitPlugin::<String>::default(),
    ));

    let endpoint = app
        .world_mut()
        .spawn(RateLimiter::<String>::from(RateLimitPolicy {
            max_entries: 2,
            ..RateLimitPolicy::from((2, 2))
        }))
        .id();

    app.world_mut()
        .run_system_once(
            move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<String>>| {
                let mut limiter = limiters.get_mut(endpoint).unwrap();
                let now = Instant::from(&*clock);
                assert_eq!(
                    RateLimitDecision::from((&mut *limiter, now, "10.0.0.1".to_string())),
                    RateLimitDecision::default()
                );
                assert_eq!(
                    RateLimitDecision::from((&mut *limiter, now, "10.0.0.1".to_string())),
                    RateLimitDecision::default()
                );
                assert_eq!(
                    RateLimitDecision::from((&mut *limiter, now, "10.0.0.1".to_string())),
                    RateLimitDecision::from(Duration::from_millis(500))
                );
                assert_eq!(RateLimitBucketCount::from(&*limiter).0, 1);
            },
        )
        .unwrap();

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(250)));
    app.update();
    let peeked = app
        .world_mut()
        .run_system_once(
            move |clock: Res<Clock>, limiters: Query<&RateLimiter<String>>| {
                let limiter = limiters.get(endpoint).unwrap();
                RateLimitDecision::from((limiter, Instant::from(&*clock), &"10.0.0.1".to_string()))
            },
        )
        .unwrap();
    assert_eq!(peeked, RateLimitDecision::from(Duration::from_millis(250)));

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(250)));
    app.world_mut()
        .run_system_once(
            move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<String>>| {
                let mut limiter = limiters.get_mut(endpoint).unwrap();
                let now = Instant::from(&*clock);
                assert!(
                    RateLimitDecision::from((&mut *limiter, now, "10.0.0.1".to_string())).allowed
                );
                assert!(
                    !RateLimitDecision::from((&mut *limiter, now, "10.0.0.1".to_string())).allowed
                );
            },
        )
        .unwrap();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    let tracked = app
        .world_mut()
        .run_system_once(move |limiters: Query<&RateLimiter<String>>| {
            RateLimitBucketCount::from(limiters.get(endpoint).unwrap()).0
        })
        .unwrap();
    assert_eq!(tracked, 0);
}
