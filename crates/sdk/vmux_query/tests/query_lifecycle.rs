use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::Active;
use vmux_job::JobsPlugin;
use vmux_query::{
    InfinitePageOutput, InfinitePages, InfiniteQueryClient, InfiniteQueryKey, InfiniteQueryPlugin,
    InfiniteQuerySubscription, MutationCompleted, MutationFailed, MutationPhase, MutationPlugin,
    MutationRecord, MutationRequest, QueryClient, QueryInFlight, QueryInvalidateTag, QueryKey,
    QueryPhase, QueryPlugin, QueryPolicy, QueryRuntimePlugin, QuerySnapshot, QuerySubscription,
};
use vmux_time::{Clock, TimePlugin};

static ITEM_CALLS: AtomicUsize = AtomicUsize::new(0);

struct ItemQuery;

fn fetch_item(key: u32) -> Result<String, String> {
    let count = ITEM_CALLS.fetch_add(1, Ordering::AcqRel) + 1;
    Ok(format!("item-{key}-v{count}"))
}

fn item_policy() -> QueryPolicy {
    QueryPolicy {
        stale_ms: 1_000,
        gc_ms: 5_000,
        retry_max: 0,
        ..QueryPolicy::default()
    }
}

fn item_tags(key: &u32) -> Vec<String> {
    vec!["items".to_string(), format!("item:{key}")]
}

static SWR_CALLS: AtomicUsize = AtomicUsize::new(0);
static SWR_GATE: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>> =
    std::sync::Mutex::new(None);

struct SwrItemQuery;

fn fetch_swr_item(key: u32) -> Result<String, String> {
    let gate = SWR_GATE.lock().unwrap().take();
    if let Some(rx) = gate {
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
    let count = SWR_CALLS.fetch_add(1, Ordering::AcqRel) + 1;
    Ok(format!("swr-{key}-v{count}"))
}

fn swr_tags(key: &u32) -> Vec<String> {
    vec!["swr-items".to_string(), format!("swr:{key}")]
}

static FLAKY_CALLS: AtomicUsize = AtomicUsize::new(0);

struct FlakyQuery;

fn fetch_flaky(key: u32) -> Result<String, String> {
    let attempt = FLAKY_CALLS.fetch_add(1, Ordering::AcqRel) + 1;
    if attempt < 3 {
        Err(format!("transient-{attempt}"))
    } else {
        Ok(format!("recovered-{key}-on-{attempt}"))
    }
}

fn flaky_policy() -> QueryPolicy {
    QueryPolicy {
        stale_ms: 1_000,
        gc_ms: 5_000,
        retry_max: 2,
        retry_base_ms: 250,
        retry_max_ms: 1_000,
        ..QueryPolicy::default()
    }
}

struct FailingQuery;

fn fetch_failing(_key: u32) -> Result<String, String> {
    Err("hard-error".to_string())
}

fn failing_policy() -> QueryPolicy {
    QueryPolicy {
        retry_max: 1,
        retry_base_ms: 100,
        retry_max_ms: 500,
        ..QueryPolicy::default()
    }
}

struct FeedQuery;

fn fetch_feed_page(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    let page_index = cursor.unwrap_or(1);
    let items = vec![
        format!("{key}-p{page_index}-a"),
        format!("{key}-p{page_index}-b"),
    ];
    let next_cursor = (page_index < 3).then_some(page_index + 1);
    let prev_cursor = page_index.checked_sub(1);
    Ok(InfinitePageOutput {
        page: items,
        next_cursor,
        prev_cursor,
        total_hint: Some(8),
    })
}

fn feed_tags(key: &String) -> Vec<String> {
    vec![format!("feed:{key}")]
}

struct RenameMutation;

fn run_rename((id, name): (u32, String)) -> Result<String, String> {
    if name.is_empty() {
        Err("empty-name".to_string())
    } else {
        Ok(format!("{id}:{name}"))
    }
}

fn rename_invalidate_tags((id, _): &(u32, String), _output: &String) -> Vec<String> {
    vec![format!("item:{id}")]
}

fn wait_until(app: &mut App, mut predicate: impl FnMut(&mut World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if predicate(app.world_mut()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for query condition"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn query_phase<Q, K, V, E>(
    world: &mut World,
    key: &K,
) -> Option<(Entity, QueryPhase, QuerySnapshot<Q, V, E>)>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let mut query = world.query::<(
        Entity,
        &QueryKey<Q, K>,
        &QueryPhase,
        &QuerySnapshot<Q, V, E>,
    )>();
    for (entity, entry_key, phase, snapshot) in query.iter(world) {
        if &entry_key.key == key {
            return Some((entity, *phase, snapshot.clone()));
        }
    }
    None
}

#[test]
fn query_caches_fresh_hits_performs_swr_refreshes_on_tag_invalidation_and_evicts_inactive() {
    SWR_CALLS.store(0, Ordering::Release);
    *SWR_GATE.lock().unwrap() = None;
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<SwrItemQuery, u32, String>::new(fetch_swr_item)
            .with_policy(item_policy())
            .with_tags(swr_tags),
    ));
    app.insert_resource(Clock::fake(10_000));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<SwrItemQuery, u32, String>| client.fetch(42))
        .unwrap();
    wait_until(&mut app, |world| {
        query_phase::<SwrItemQuery, u32, String, String>(world, &42)
            .is_some_and(|(_, phase, _)| phase == QueryPhase::Ready)
    });
    let (entity, phase, first) =
        query_phase::<SwrItemQuery, u32, String, String>(app.world_mut(), &42).unwrap();
    assert_eq!(phase, QueryPhase::Ready);
    assert_eq!(first.revision, 1);
    let calls_after_first = SWR_CALLS.load(Ordering::Acquire);

    app.world_mut()
        .run_system_once(|mut client: QueryClient<SwrItemQuery, u32, String>| client.fetch(42))
        .unwrap();
    app.update();
    assert_eq!(SWR_CALLS.load(Ordering::Acquire), calls_after_first);

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(1_500));
    let (swr_tx, swr_rx) = std::sync::mpsc::channel();
    *SWR_GATE.lock().unwrap() = Some(swr_rx);
    app.world_mut()
        .run_system_once(|mut client: QueryClient<SwrItemQuery, u32, String>| client.fetch(42))
        .unwrap();
    app.update();
    let (_, swr_phase, swr_snapshot) =
        query_phase::<SwrItemQuery, u32, String, String>(app.world_mut(), &42).unwrap();
    assert_eq!(swr_phase, QueryPhase::Refreshing);
    assert_eq!(swr_snapshot.data, first.data);
    let _ = swr_tx.send(());

    wait_until(&mut app, |world| {
        query_phase::<SwrItemQuery, u32, String, String>(world, &42)
            .is_some_and(|(_, p, s)| p == QueryPhase::Ready && s.revision == 2)
    });

    app.world_mut()
        .write_message(QueryInvalidateTag::from("swr:42"));
    wait_until(&mut app, |world| {
        query_phase::<SwrItemQuery, u32, String, String>(world, &42)
            .is_some_and(|(_, p, s)| p == QueryPhase::Ready && s.revision == 3)
    });

    app.world_mut().entity_mut(entity).remove::<Active>();
    app.update();
    assert!(query_phase::<SwrItemQuery, u32, String, String>(app.world_mut(), &42).is_some());

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(5_500));
    app.update();
    assert!(query_phase::<SwrItemQuery, u32, String, String>(app.world_mut(), &42).is_none());
}

#[test]
fn query_retries_with_deterministic_backoff_and_settles_on_permanent_error() {
    FLAKY_CALLS.store(0, Ordering::Release);
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<FlakyQuery, u32, String>::new(fetch_flaky).with_policy(flaky_policy()),
        QueryPlugin::<FailingQuery, u32, String>::new(fetch_failing).with_policy(failing_policy()),
    ));
    app.insert_resource(Clock::fake(20_000));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<FlakyQuery, u32, String>| client.fetch(7))
        .unwrap();
    wait_until(&mut app, |world| {
        let mut q = world.query::<(&QueryKey<FlakyQuery, u32>, Option<&QueryInFlight>)>();
        q.iter(world)
            .any(|(k, inflight)| k.key == 7 && inflight.is_none())
    });
    assert_eq!(FLAKY_CALLS.load(Ordering::Acquire), 1);

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(250));
    wait_until(&mut app, |world| {
        FLAKY_CALLS.load(Ordering::Acquire) >= 2
            && world
                .query::<(&QueryKey<FlakyQuery, u32>, Option<&QueryInFlight>)>()
                .iter(world)
                .any(|(k, inflight)| k.key == 7 && inflight.is_none())
    });

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(500));
    wait_until(&mut app, |world| {
        query_phase::<FlakyQuery, u32, String, String>(world, &7)
            .is_some_and(|(_, phase, _)| phase == QueryPhase::Ready)
    });
    let (_, _, recovered) =
        query_phase::<FlakyQuery, u32, String, String>(app.world_mut(), &7).unwrap();
    assert_eq!(recovered.data.as_deref(), Some("recovered-7-on-3"));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<FailingQuery, u32, String>| client.fetch(9))
        .unwrap();
    wait_until(&mut app, |world| {
        world
            .query::<(&QueryKey<FailingQuery, u32>, Option<&QueryInFlight>)>()
            .iter(world)
            .any(|(k, inflight)| k.key == 9 && inflight.is_none())
    });
    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(150));
    wait_until(&mut app, |world| {
        query_phase::<FailingQuery, u32, String, String>(world, &9)
            .is_some_and(|(_, phase, _)| phase == QueryPhase::Error)
    });
    let (_, _, failed) =
        query_phase::<FailingQuery, u32, String, String>(app.world_mut(), &9).unwrap();
    assert_eq!(failed.error.as_deref(), Some("hard-error"));
}

static CANCEL_GATE: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>> =
    std::sync::Mutex::new(None);

struct BlockedQuery;

fn fetch_blocked(key: u32) -> Result<String, String> {
    let rx = CANCEL_GATE.lock().unwrap().take();
    if let Some(rx) = rx {
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
    Ok(format!("blocked-{key}"))
}

#[test]
fn query_cancel_and_explicit_invalidate_work_cleanly() {
    let (tx, rx) = std::sync::mpsc::channel();
    *CANCEL_GATE.lock().unwrap() = Some(rx);
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<BlockedQuery, u32, String>::new(fetch_blocked),
    ));
    app.insert_resource(Clock::fake(30_000));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<BlockedQuery, u32, String>| client.fetch(11))
        .unwrap();
    app.update();
    app.world_mut()
        .run_system_once(|mut client: QueryClient<BlockedQuery, u32, String>| client.cancel(11))
        .unwrap();
    app.update();
    let _ = tx.send(());
    app.update();
    let (_, phase, _) =
        query_phase::<BlockedQuery, u32, String, String>(app.world_mut(), &11).unwrap();
    assert_eq!(phase, QueryPhase::Idle);

    app.world_mut()
        .run_system_once(|mut client: QueryClient<BlockedQuery, u32, String>| {
            client.invalidate(Some(11))
        })
        .unwrap();
    wait_until(&mut app, |world| {
        query_phase::<BlockedQuery, u32, String, String>(world, &11)
            .is_some_and(|(_, p, _)| p == QueryPhase::Ready)
    });
}

#[test]
fn infinite_query_appends_next_pages_and_prepends_previous_pages() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<FeedQuery, String, u32, Vec<String>>::new(fetch_feed_page)
            .with_tags(feed_tags),
    ));
    app.insert_resource(Clock::fake(40_000));

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FeedQuery, String, u32, Vec<String>>| {
                client.fetch("timeline".to_string());
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        let mut q = world.query::<(
            &InfiniteQueryKey<FeedQuery, String>,
            &QueryPhase,
            &InfinitePages<FeedQuery, Vec<String>, u32>,
        )>();
        q.iter(world).any(|(k, p, pages)| {
            k.key == "timeline" && *p == QueryPhase::Ready && pages.pages.len() == 1
        })
    });

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FeedQuery, String, u32, Vec<String>>| {
                client.fetch_next("timeline".to_string());
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        let mut q = world.query::<(
            &InfiniteQueryKey<FeedQuery, String>,
            &QueryPhase,
            &InfinitePages<FeedQuery, Vec<String>, u32>,
        )>();
        q.iter(world).any(|(k, p, pages)| {
            k.key == "timeline" && *p == QueryPhase::Ready && pages.pages.len() == 2
        })
    });

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FeedQuery, String, u32, Vec<String>>| {
                client.fetch_previous("timeline".to_string());
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        let mut q = world.query::<(
            &InfiniteQueryKey<FeedQuery, String>,
            &QueryPhase,
            &InfinitePages<FeedQuery, Vec<String>, u32>,
        )>();
        q.iter(world).any(|(k, p, pages)| {
            k.key == "timeline" && *p == QueryPhase::Ready && pages.pages.len() == 3
        })
    });

    let mut q = app.world_mut().query::<(
        &InfiniteQueryKey<FeedQuery, String>,
        &InfinitePages<FeedQuery, Vec<String>, u32>,
    )>();
    let (_, pages) = q
        .iter(app.world())
        .find(|(k, _)| k.key == "timeline")
        .unwrap();
    assert_eq!(pages.pages[0], vec!["timeline-p0-a", "timeline-p0-b"]);
    assert_eq!(pages.pages[1], vec!["timeline-p1-a", "timeline-p1-b"]);
    assert_eq!(pages.pages[2], vec!["timeline-p2-a", "timeline-p2-b"]);
    assert!(pages.has_next);
    assert!(!pages.has_prev);
}

#[test]
fn mutation_invalidates_matching_queries_on_success_and_emits_rollback_on_failure() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<ItemQuery, u32, String>::new(fetch_item)
            .with_policy(item_policy())
            .with_tags(item_tags),
        MutationPlugin::<RenameMutation, (u32, String), String, String>::new(run_rename)
            .with_invalidate_tags(rename_invalidate_tags),
    ));
    app.insert_resource(Clock::fake(50_000));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<ItemQuery, u32, String>| client.fetch(5))
        .unwrap();
    wait_until(&mut app, |world| {
        query_phase::<ItemQuery, u32, String, String>(world, &5)
            .is_some_and(|(_, p, s)| p == QueryPhase::Ready && s.revision == 1)
    });

    app.world_mut()
        .run_system_once(
            |mut requests: MessageWriter<
                MutationRequest<RenameMutation, (u32, String), String>,
            >| {
                requests.write(MutationRequest::from((5, "updated".to_string())));
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        query_phase::<ItemQuery, u32, String, String>(world, &5)
            .is_some_and(|(_, p, s)| p == QueryPhase::Ready && s.revision == 2)
    });

    let completed_count = app
        .world_mut()
        .query::<(
            &MutationPhase,
            &MutationRecord<RenameMutation, (u32, String), String, String>,
        )>()
        .iter(app.world())
        .filter(|(phase, record)| {
            **phase == MutationPhase::Succeeded && record.output.as_deref() == Some("5:updated")
        })
        .count();
    assert_eq!(completed_count, 1);

    app.world_mut()
        .run_system_once(
            |mut requests: MessageWriter<
                MutationRequest<RenameMutation, (u32, String), String>,
            >| {
                requests.write(MutationRequest::from((
                    (5, String::new()),
                    "previous-label".to_string(),
                    Vec::new(),
                )));
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        world
            .query::<(
                &MutationPhase,
                &MutationRecord<RenameMutation, (u32, String), String, String>,
            )>()
            .iter(world)
            .any(|(phase, record)| {
                *phase == MutationPhase::Failed
                    && record.error.as_deref() == Some("empty-name")
                    && record.rollback.as_deref() == Some("previous-label")
            })
    });

    let mut failed_reader = app
        .world()
        .resource::<Messages<MutationFailed<RenameMutation, String>>>()
        .get_cursor();
    let failed_events: Vec<_> = failed_reader
        .read(
            app.world()
                .resource::<Messages<MutationFailed<RenameMutation, String>>>(),
        )
        .collect();
    assert!(
        failed_events
            .iter()
            .any(|ev| ev.rollback.as_deref() == Some("previous-label"))
    );

    let mut completed_reader = app
        .world()
        .resource::<Messages<MutationCompleted<RenameMutation, String>>>()
        .get_cursor();
    let _ = completed_reader.read(
        app.world()
            .resource::<Messages<MutationCompleted<RenameMutation, String>>>(),
    );
    let _ = PhantomData::<RenameMutation>;
}

#[test]
fn query_subscription_component_drives_auto_fetch_key_switch_and_despawn_gc_in_ecs() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<ItemQuery, u32, String>::new(fetch_item)
            .with_policy(item_policy())
            .with_tags(item_tags),
        InfiniteQueryPlugin::<FeedQuery, String, u32, Vec<String>>::new(fetch_feed_page)
            .with_tags(feed_tags),
    ));
    app.insert_resource(Clock::fake(60_000));

    let page = app
        .world_mut()
        .spawn((
            QuerySubscription::<ItemQuery, u32> {
                key: 101,
                force: false,
                policy: None,
                tags: Vec::new(),
                marker: PhantomData,
            },
            InfiniteQuerySubscription::<FeedQuery, String> {
                key: "sub-feed".to_string(),
                force: false,
                policy: Some(QueryPolicy {
                    stale_ms: 1_000,
                    gc_ms: 5_000,
                    ..QueryPolicy::default()
                }),
                max_pages: None,
                tags: Vec::new(),
                marker: PhantomData,
            },
        ))
        .id();

    wait_until(&mut app, |world| {
        query_phase::<ItemQuery, u32, String, String>(world, &101)
            .is_some_and(|(_, p, _)| p == QueryPhase::Ready)
            && world
                .query::<(
                    &InfiniteQueryKey<FeedQuery, String>,
                    &QueryPhase,
                    &InfinitePages<FeedQuery, Vec<String>, u32>,
                )>()
                .iter(world)
                .any(|(k, p, pages)| {
                    k.key == "sub-feed" && *p == QueryPhase::Ready && pages.pages.len() == 1
                })
    });

    app.world_mut()
        .entity_mut(page)
        .get_mut::<QuerySubscription<ItemQuery, u32>>()
        .unwrap()
        .key = 202;

    wait_until(&mut app, |world| {
        query_phase::<ItemQuery, u32, String, String>(world, &202)
            .is_some_and(|(_, p, _)| p == QueryPhase::Ready)
    });

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(5_500));
    app.update();
    assert!(query_phase::<ItemQuery, u32, String, String>(app.world_mut(), &101).is_none());
    assert!(query_phase::<ItemQuery, u32, String, String>(app.world_mut(), &202).is_some());

    app.world_mut().entity_mut(page).despawn();
    app.update();
    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(5_500));
    app.update();
    assert!(query_phase::<ItemQuery, u32, String, String>(app.world_mut(), &202).is_none());
    let feed_remaining = app
        .world_mut()
        .query::<&InfiniteQueryKey<FeedQuery, String>>()
        .iter(app.world())
        .any(|k| k.key == "sub-feed");
    assert!(!feed_remaining);
}

struct PanickingQuery;

fn fetch_panicking(_key: u32) -> Result<String, String> {
    panic!("worker exploded");
}

#[test]
fn query_worker_panic_surfaces_as_error_via_blocking_task_plugin() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<PanickingQuery, u32, String>::new(fetch_panicking).with_policy(QueryPolicy {
            retry_max: 0,
            ..QueryPolicy::default()
        }),
    ));
    app.insert_resource(Clock::fake(70_000));

    app.world_mut()
        .run_system_once(|mut client: QueryClient<PanickingQuery, u32, String>| client.fetch(1))
        .unwrap();
    wait_until(&mut app, |world| {
        query_phase::<PanickingQuery, u32, String, String>(world, &1)
            .is_some_and(|(_, phase, _)| phase == QueryPhase::Error)
    });
    let (_, _, snapshot) =
        query_phase::<PanickingQuery, u32, String, String>(app.world_mut(), &1).unwrap();
    assert!(
        snapshot
            .error
            .as_deref()
            .is_some_and(|msg| msg.contains("worker exploded"))
    );
}
