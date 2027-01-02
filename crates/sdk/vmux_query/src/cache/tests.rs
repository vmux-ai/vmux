use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::{AsyncIoTask, TaskError};
use vmux_time::{Clock, ClockAdvanced};

use crate::{
    CacheCancel, CacheFetch, CacheInvalidate, CacheMeta, CacheSubscription, FetchPending,
    InvalidateTag, Phase, Policy, QueryCachePlugin,
};

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
struct GreetingKey(String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct Greeting(String);

#[derive(Resource, Default)]
struct FetchCount(Arc<AtomicUsize>);

#[derive(Resource, Default)]
struct FailUntil(usize);

fn sync_fetch(
    pending: Query<(Entity, &GreetingKey), Added<FetchPending<Greeting>>>,
    count: Res<FetchCount>,
    mut commands: Commands,
) {
    for (entity, key) in &pending {
        let calls = count.0.fetch_add(1, Ordering::SeqCst) + 1;
        commands
            .entity(entity)
            .insert(Greeting(format!("Hello, {} #{calls}!", key.0)));
    }
}

fn async_fetch(
    pending: Query<(Entity, &GreetingKey), Added<FetchPending<Greeting>>>,
    count: Res<FetchCount>,
    mut commands: Commands,
) {
    for (entity, key) in &pending {
        let name = key.0.clone();
        let counter = count.0.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                let calls = counter.fetch_add(1, Ordering::SeqCst) + 1;
                Ok::<_, String>(Greeting(format!("Async {name} #{calls}")))
            }));
    }
}

fn flaky_fetch(
    pending: Query<(Entity, &GreetingKey), Added<FetchPending<Greeting>>>,
    count: Res<FetchCount>,
    fail_until: Res<FailUntil>,
    mut commands: Commands,
) {
    for (entity, key) in &pending {
        let attempt = count.0.fetch_add(1, Ordering::SeqCst) + 1;
        if attempt <= fail_until.0 {
            commands
                .entity(entity)
                .insert(TaskError::<Greeting, String>::failed(format!(
                    "temporary failure #{attempt}"
                )));
        } else {
            commands
                .entity(entity)
                .insert(Greeting(format!("Recovered {} on #{attempt}", key.0)));
        }
    }
}

fn wait_until(app: &mut App, check: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        if check(app.world()) {
            return;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
}

#[test]
fn sync_fetch_deduplicates_and_swr_revalidates_after_stale_ms() {
    let mut app = App::new();
    let clock = Clock::from(1_000);
    app.insert_resource(clock)
        .init_resource::<FetchCount>()
        .add_plugins((
            vmux_time::TimePlugin,
            vmux_job::JobsPlugin,
            crate::QueryRuntimePlugin,
            QueryCachePlugin::<GreetingKey, Greeting>::default(),
        ))
        .add_systems(Update, sync_fetch);

    app.world_mut()
        .run_system_once(
            |mut writer: MessageWriter<CacheFetch<GreetingKey, Greeting>>| {
                writer.write(CacheFetch::from(GreetingKey("vmux".into())));
                writer.write(CacheFetch::from(GreetingKey("vmux".into())));
            },
        )
        .unwrap();
    app.update();
    app.update();

    let (phase, value, revision) = app
        .world_mut()
        .run_system_once(
            |entries: Query<(
                &GreetingKey,
                &Phase,
                Option<&Greeting>,
                &CacheMeta<Greeting>,
            )>| {
                entries
                    .iter()
                    .find(|(key, _, _, _)| **key == GreetingKey("vmux".into()))
                    .map(|(_, phase, value, meta)| (*phase, value.cloned(), meta.revision))
                    .unwrap()
            },
        )
        .unwrap();
    assert_eq!(phase, Phase::Ready);
    assert_eq!(value, Some(Greeting("Hello, vmux #1!".into())));
    assert_eq!(revision, 1);
    assert_eq!(
        app.world()
            .resource::<FetchCount>()
            .0
            .load(Ordering::SeqCst),
        1
    );

    app.world_mut()
        .run_system_once(
            |mut writer: MessageWriter<CacheFetch<GreetingKey, Greeting>>| {
                writer.write(CacheFetch::from(GreetingKey("vmux".into())));
            },
        )
        .unwrap();
    app.update();
    assert_eq!(
        app.world()
            .resource::<FetchCount>()
            .0
            .load(Ordering::SeqCst),
        1
    );

    let _ = ClockAdvanced::from((
        app.world().resource::<Clock>(),
        Duration::from_millis(31_000),
    ));
    app.world_mut()
        .run_system_once(
            |mut writer: MessageWriter<CacheFetch<GreetingKey, Greeting>>| {
                writer.write(CacheFetch::from(GreetingKey("vmux".into())));
            },
        )
        .unwrap();
    app.update();
    app.update();

    let (phase, value, revision) = app
        .world_mut()
        .run_system_once(
            |entries: Query<(
                &GreetingKey,
                &Phase,
                Option<&Greeting>,
                &CacheMeta<Greeting>,
            )>| {
                entries
                    .iter()
                    .find(|(key, _, _, _)| **key == GreetingKey("vmux".into()))
                    .map(|(_, phase, value, meta)| (*phase, value.cloned(), meta.revision))
                    .unwrap()
            },
        )
        .unwrap();
    assert_eq!(phase, Phase::Ready);
    assert_eq!(value, Some(Greeting("Hello, vmux #2!".into())));
    assert_eq!(revision, 2);
}

#[test]
fn async_io_task_resolves_directly_into_value_component() {
    let mut app = App::new();
    app.init_resource::<FetchCount>()
        .add_plugins((
            vmux_time::TimePlugin,
            vmux_job::JobsPlugin,
            crate::QueryRuntimePlugin,
            QueryCachePlugin::<GreetingKey, Greeting>::default(),
        ))
        .add_systems(Update, async_fetch);

    app.world_mut()
        .run_system_once(
            |mut writer: MessageWriter<CacheFetch<GreetingKey, Greeting>>| {
                writer.write(CacheFetch::from(GreetingKey("async".into())));
            },
        )
        .unwrap();

    wait_until(&mut app, |world| {
        world
            .iter_entities()
            .any(|entity| entity.get::<Phase>() == Some(&Phase::Ready))
    });

    let value = app
        .world_mut()
        .run_system_once(|entries: Query<(&GreetingKey, Option<&Greeting>)>| {
            entries
                .iter()
                .find(|(key, _)| **key == GreetingKey("async".into()))
                .and_then(|(_, value)| value.cloned())
        })
        .unwrap();
    assert_eq!(value, Some(Greeting("Async async #1".into())));
}

#[test]
fn retry_backoff_recovers_after_transient_errors() {
    let mut app = App::new();
    let clock = Clock::from(5_000);
    app.insert_resource(clock)
        .init_resource::<FetchCount>()
        .insert_resource(FailUntil(2))
        .add_plugins((
            vmux_time::TimePlugin,
            vmux_job::JobsPlugin,
            crate::QueryRuntimePlugin,
            QueryCachePlugin::<GreetingKey, Greeting>::default(),
        ))
        .add_systems(Update, flaky_fetch);

    app.world_mut()
        .run_system_once(
            |mut writer: MessageWriter<CacheFetch<GreetingKey, Greeting>>| {
                writer.write(CacheFetch {
                    key: GreetingKey("flaky".into()),
                    force: false,
                    managed: false,
                    policy: Some(Policy {
                        retry_max: 2,
                        retry_base_ms: 100,
                        retry_max_ms: 1_000,
                        ..Policy::default()
                    }),
                    tags: Vec::new(),
                    marker: PhantomData,
                });
            },
        )
        .unwrap();

    app.update();
    app.update();
    let (phase, error) = app
        .world_mut()
        .run_system_once(
            |entries: Query<(&GreetingKey, &Phase, &CacheMeta<Greeting>)>| {
                entries
                    .iter()
                    .find(|(key, _, _)| **key == GreetingKey("flaky".into()))
                    .map(|(_, phase, meta)| (*phase, meta.error.clone()))
                    .unwrap()
            },
        )
        .unwrap();
    assert_eq!(phase, Phase::Pending);
    assert_eq!(error.as_deref(), Some("temporary failure #1"));

    let _ = ClockAdvanced::from((app.world().resource::<Clock>(), Duration::from_millis(100)));
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<FetchCount>()
            .0
            .load(Ordering::SeqCst),
        2
    );

    let _ = ClockAdvanced::from((app.world().resource::<Clock>(), Duration::from_millis(200)));
    app.update();
    app.update();

    let (phase, value, error) = app
        .world_mut()
        .run_system_once(
            |entries: Query<(
                &GreetingKey,
                &Phase,
                Option<&Greeting>,
                &CacheMeta<Greeting>,
            )>| {
                entries
                    .iter()
                    .find(|(key, _, _, _)| **key == GreetingKey("flaky".into()))
                    .map(|(_, phase, value, meta)| (*phase, value.cloned(), meta.error.clone()))
                    .unwrap()
            },
        )
        .unwrap();
    assert_eq!(phase, Phase::Ready);
    assert_eq!(value, Some(Greeting("Recovered flaky on #3".into())));
    assert_eq!(error, None);
}

#[test]
fn subscription_tag_invalidation_cancel_and_gc_eviction() {
    let mut app = App::new();
    let clock = Clock::from(10_000);
    app.insert_resource(clock)
        .init_resource::<FetchCount>()
        .add_plugins((
            vmux_time::TimePlugin,
            vmux_job::JobsPlugin,
            crate::QueryRuntimePlugin,
            QueryCachePlugin::<GreetingKey, Greeting>::default(),
        ))
        .add_systems(Update, sync_fetch);

    let subscriber = app
        .world_mut()
        .spawn(CacheSubscription::<GreetingKey, Greeting> {
            key: GreetingKey("tagged".into()),
            force: false,
            policy: Some(Policy {
                gc_ms: 500,
                ..Policy::default()
            }),
            tags: vec!["greetings".into()],
            marker: PhantomData,
        })
        .id();

    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<FetchCount>()
            .0
            .load(Ordering::SeqCst),
        1
    );

    app.world_mut()
        .run_system_once(|mut writer: MessageWriter<InvalidateTag>| {
            writer.write(InvalidateTag::from("greetings"));
        })
        .unwrap();
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<FetchCount>()
            .0
            .load(Ordering::SeqCst),
        2
    );

    app.world_mut()
        .run_system_once(
            |mut invalidate: MessageWriter<CacheInvalidate<GreetingKey, Greeting>>,
             mut cancel: MessageWriter<CacheCancel<GreetingKey, Greeting>>| {
                invalidate.write(CacheInvalidate::from(Some(GreetingKey("tagged".into()))));
                cancel.write(CacheCancel::from(GreetingKey("tagged".into())));
            },
        )
        .unwrap();
    app.update();
    let phase = app
        .world_mut()
        .run_system_once(|entries: Query<(&GreetingKey, &Phase)>| {
            entries
                .iter()
                .find(|(key, _)| **key == GreetingKey("tagged".into()))
                .map(|(_, phase)| *phase)
                .unwrap()
        })
        .unwrap();
    assert_eq!(phase, Phase::Ready);

    app.world_mut().entity_mut(subscriber).despawn();
    app.update();
    app.update();
    let _ = ClockAdvanced::from((app.world().resource::<Clock>(), Duration::from_millis(600)));
    app.update();

    let remaining = app
        .world_mut()
        .query::<&CacheMeta<Greeting>>()
        .iter(app.world())
        .count();
    assert_eq!(remaining, 0);
}
