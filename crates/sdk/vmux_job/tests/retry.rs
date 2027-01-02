use std::time::Duration;

use bevy_app::App;
use bevy_ecs::message::{Message, Messages};
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_job::{
    RetryAttemptFailed, RetryExhausted, RetryPlugin, RetryPolicy, RetryReady, RetryScheduled,
    RetryState,
};

struct SyncJob;
struct IndexJob;

fn drain<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

#[test]
fn exponential_backoff_caps_at_max_delay_and_exhausts_deterministically() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone()).add_plugins((
        RetryPlugin::<SyncJob>::default(),
        RetryPlugin::<SyncJob>::default(),
    ));

    let entity = app
        .world_mut()
        .spawn((
            RetryPolicy {
                max_attempts: 4,
                base_delay_ms: 100,
                max_delay_ms: 250,
            },
            RetryState::default(),
        ))
        .id();

    app.world_mut()
        .write_message(RetryAttemptFailed::<SyncJob>::from(entity));
    app.update();

    let scheduled = drain::<RetryScheduled<SyncJob>>(&mut app);
    assert_eq!(scheduled.len(), 1);
    assert_eq!(scheduled[0].attempt, 1);
    assert_eq!(scheduled[0].delay_ms, 100);
    assert_eq!(scheduled[0].retry_at_ms, 1_100);
    assert!(drain::<RetryReady<SyncJob>>(&mut app).is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(99)));
    app.update();
    assert!(drain::<RetryReady<SyncJob>>(&mut app).is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(1)));
    app.update();
    let ready = drain::<RetryReady<SyncJob>>(&mut app);
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].entity, entity);
    assert_eq!(ready[0].attempt, 1);
    assert_eq!(
        app.world()
            .get::<RetryState>(entity)
            .unwrap()
            .next_retry_at_ms,
        None
    );

    app.world_mut()
        .write_message(RetryAttemptFailed::<SyncJob>::from(entity));
    app.update();
    let scheduled = drain::<RetryScheduled<SyncJob>>(&mut app);
    assert_eq!(scheduled[0].attempt, 2);
    assert_eq!(scheduled[0].delay_ms, 200);
    assert_eq!(scheduled[0].retry_at_ms, 1_300);

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(200)));
    app.update();
    assert_eq!(drain::<RetryReady<SyncJob>>(&mut app).len(), 1);

    app.world_mut()
        .write_message(RetryAttemptFailed::<SyncJob>::from(entity));
    app.update();
    let scheduled = drain::<RetryScheduled<SyncJob>>(&mut app);
    assert_eq!(scheduled[0].attempt, 3);
    assert_eq!(scheduled[0].delay_ms, 250);
    assert_eq!(scheduled[0].retry_at_ms, 1_550);

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(250)));
    app.update();
    assert_eq!(drain::<RetryReady<SyncJob>>(&mut app).len(), 1);

    app.world_mut()
        .write_message(RetryAttemptFailed::<SyncJob>::from(entity));
    app.update();
    assert!(drain::<RetryScheduled<SyncJob>>(&mut app).is_empty());
    let exhausted = drain::<RetryExhausted<SyncJob>>(&mut app);
    assert_eq!(exhausted.len(), 1);
    assert_eq!(exhausted[0].entity, entity);
    assert_eq!(exhausted[0].attempts, 4);
}

#[test]
fn distinct_retry_domains_fire_independently() {
    let clock = Clock::from(500);
    let mut app = App::new();
    app.insert_resource(clock.clone()).add_plugins((
        RetryPlugin::<SyncJob>::default(),
        RetryPlugin::<IndexJob>::default(),
    ));

    let sync_entity = app
        .world_mut()
        .spawn((
            RetryPolicy {
                max_attempts: 3,
                base_delay_ms: 50,
                max_delay_ms: 500,
            },
            RetryState::default(),
        ))
        .id();
    let index_entity = app
        .world_mut()
        .spawn((
            RetryPolicy {
                max_attempts: 3,
                base_delay_ms: 200,
                max_delay_ms: 500,
            },
            RetryState::default(),
        ))
        .id();

    app.world_mut()
        .write_message(RetryAttemptFailed::<SyncJob>::from(sync_entity));
    app.world_mut()
        .write_message(RetryAttemptFailed::<IndexJob>::from(index_entity));
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(60)));
    app.update();
    assert_eq!(drain::<RetryReady<SyncJob>>(&mut app).len(), 1);
    assert!(drain::<RetryReady<IndexJob>>(&mut app).is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(140)));
    app.update();
    assert!(drain::<RetryReady<SyncJob>>(&mut app).is_empty());
    assert_eq!(drain::<RetryReady<IndexJob>>(&mut app).len(), 1);
}
