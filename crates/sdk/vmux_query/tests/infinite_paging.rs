use std::marker::PhantomData;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_job::JobsPlugin;
use vmux_query::{
    InfiniteInFlight, InfinitePageOutput, InfinitePages, InfiniteQueryClient, InfiniteQueryKey,
    InfiniteQueryPlugin, InfiniteQuerySubscription, PagedListSnapshot, QueryPhase, QueryPolicy,
    QueryRuntimePlugin,
};
use vmux_time::{Clock, TimePlugin};

fn wait_until(app: &mut App, mut predicate: impl FnMut(&mut World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if predicate(app.world_mut()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for infinite query condition"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct WindowFeed;

fn fetch_window_feed(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    let page = cursor.unwrap_or(1);
    let items = vec![format!("{key}-p{page}-1"), format!("{key}-p{page}-2")];
    let next_cursor = (page < 5).then_some(page + 1);
    let prev_cursor = (page > 1).then_some(page - 1);
    Ok(InfinitePageOutput {
        page: items,
        next_cursor,
        prev_cursor,
        total_hint: Some(10),
    })
}

#[test]
fn max_pages_sliding_window_evicts_oldest_and_preserves_cursor_consistency() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<WindowFeed, String, u32, Vec<String>>::new(fetch_window_feed),
    ));
    app.insert_resource(Clock::fake(10_000));

    app.world_mut()
        .spawn(InfiniteQuerySubscription::<WindowFeed, String> {
            key: "repo".to_string(),
            force: false,
            policy: None,
            max_pages: Some(2),
            tags: Vec::new(),
            marker: PhantomData,
        });

    wait_until(&mut app, |world| {
        world
            .query::<(&InfiniteQueryKey<WindowFeed, String>, &QueryPhase)>()
            .iter(world)
            .any(|(k, p)| k.key == "repo" && *p == QueryPhase::Ready)
    });

    for expected_rev in [2_u64, 3_u64] {
        app.world_mut()
            .run_system_once(
                |mut client: InfiniteQueryClient<WindowFeed, String, u32, Vec<String>>| {
                    client.fetch_next("repo".to_string());
                },
            )
            .unwrap();
        wait_until(&mut app, |world| {
            world
                .query::<(
                    &InfiniteQueryKey<WindowFeed, String>,
                    &QueryPhase,
                    &InfinitePages<WindowFeed, Vec<String>, u32>,
                )>()
                .iter(world)
                .any(|(k, p, pages)| {
                    k.key == "repo" && *p == QueryPhase::Ready && pages.revision == expected_rev
                })
        });
    }

    let snapshot = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<WindowFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"repo".to_string())
            },
        )
        .unwrap()
        .unwrap();

    assert_eq!(
        snapshot,
        PagedListSnapshot {
            items: vec![
                "repo-p2-1".to_string(),
                "repo-p2-2".to_string(),
                "repo-p3-1".to_string(),
                "repo-p3-2".to_string(),
            ],
            total_hint: Some(10),
            has_more: true,
            has_prev: true,
            loading_more: false,
            loading_prev: false,
            failed: false,
            error: None,
            revision: 3,
        }
    );

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<WindowFeed, String, u32, Vec<String>>| {
                client.fetch_previous("repo".to_string());
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<WindowFeed, String>,
                &QueryPhase,
                &InfinitePages<WindowFeed, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, p, pages)| k.key == "repo" && *p == QueryPhase::Ready && pages.revision == 4)
    });

    let back_snapshot = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<WindowFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"repo".to_string())
            },
        )
        .unwrap()
        .unwrap();

    assert_eq!(
        back_snapshot.items,
        vec![
            "repo-p1-1".to_string(),
            "repo-p1-2".to_string(),
            "repo-p2-1".to_string(),
            "repo-p2-2".to_string(),
        ]
    );
    assert!(back_snapshot.has_more);
    assert!(!back_snapshot.has_prev);
}

static KEY_CHANGE_GATE: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);

struct SwitchFeed;

fn fetch_switch_feed(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    if key == "slow-old" {
        let rx = KEY_CHANGE_GATE.lock().unwrap().take();
        if let Some(rx) = rx {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
    let page = cursor.unwrap_or(1);
    Ok(InfinitePageOutput {
        page: vec![format!("{key}-p{page}")],
        next_cursor: Some(page + 1),
        prev_cursor: None,
        total_hint: None,
    })
}

#[test]
fn subscription_key_change_cancels_inflight_and_resets_cursor_for_new_key() {
    let (tx, rx) = mpsc::channel();
    *KEY_CHANGE_GATE.lock().unwrap() = Some(rx);

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<SwitchFeed, String, u32, Vec<String>>::new(fetch_switch_feed),
    ));
    app.insert_resource(Clock::fake(20_000));

    let sub = app
        .world_mut()
        .spawn(InfiniteQuerySubscription::<SwitchFeed, String>::from(
            "slow-old".to_string(),
        ))
        .id();

    app.update();
    let old_in_flight = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<SwitchFeed, String, u32, Vec<String>>| {
                client.is_in_flight(&"slow-old".to_string())
            },
        )
        .unwrap();
    assert!(old_in_flight);

    app.world_mut()
        .entity_mut(sub)
        .get_mut::<InfiniteQuerySubscription<SwitchFeed, String>>()
        .unwrap()
        .key = "fast-new".to_string();

    app.update();
    let (old_still_in_flight, old_phase) = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<SwitchFeed, String, u32, Vec<String>>| {
                let in_flight = client.is_in_flight(&"slow-old".to_string());
                let phase = client.pages(&"slow-old".to_string()).map(|(p, _)| p);
                (in_flight, phase)
            },
        )
        .unwrap();
    assert!(!old_still_in_flight);
    assert_eq!(old_phase, Some(QueryPhase::Idle));

    let _ = tx.send(());

    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<SwitchFeed, String>,
                &QueryPhase,
                &InfinitePages<SwitchFeed, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, p, pages)| {
                k.key == "fast-new" && *p == QueryPhase::Ready && pages.pages.len() == 1
            })
    });

    let new_snapshot = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<SwitchFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"fast-new".to_string())
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(new_snapshot.items, vec!["fast-new-p1".to_string()]);
    assert!(new_snapshot.has_more);
}

static DEDUPE_CALLS: AtomicUsize = AtomicUsize::new(0);
static DEDUPE_GATE: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);

struct DedupeFeed;

fn fetch_dedupe_feed(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    DEDUPE_CALLS.fetch_add(1, Ordering::AcqRel);
    let page = cursor.unwrap_or(1);
    if page == 2 {
        let rx = DEDUPE_GATE.lock().unwrap().take();
        if let Some(rx) = rx {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
    Ok(InfinitePageOutput {
        page: vec![format!("{key}-p{page}")],
        next_cursor: (page < 4).then_some(page + 1),
        prev_cursor: None,
        total_hint: Some(4),
    })
}

#[test]
fn duplicate_scroll_triggers_are_deduplicated_same_frame_and_in_flight() {
    DEDUPE_CALLS.store(0, Ordering::Release);
    *DEDUPE_GATE.lock().unwrap() = None;

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<DedupeFeed, String, u32, Vec<String>>::new(fetch_dedupe_feed),
    ));
    app.insert_resource(Clock::fake(30_000));

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<DedupeFeed, String, u32, Vec<String>>| {
                client.fetch("list".to_string());
                client.fetch_next("list".to_string());
            },
        )
        .unwrap();

    wait_until(&mut app, |world| {
        world
            .query::<(&InfiniteQueryKey<DedupeFeed, String>, &QueryPhase)>()
            .iter(world)
            .any(|(k, p)| k.key == "list" && *p == QueryPhase::Ready)
    });
    assert_eq!(DEDUPE_CALLS.load(Ordering::Acquire), 1);

    let (tx, rx) = mpsc::channel();
    *DEDUPE_GATE.lock().unwrap() = Some(rx);

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<DedupeFeed, String, u32, Vec<String>>| {
                client.fetch_next("list".to_string());
                client.fetch_next("list".to_string());
                client.fetch_next("list".to_string());
            },
        )
        .unwrap();
    app.update();

    let loading_snap = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<DedupeFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"list".to_string())
            },
        )
        .unwrap()
        .unwrap();
    assert!(loading_snap.loading_more);
    assert!(!loading_snap.loading_prev);

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<DedupeFeed, String, u32, Vec<String>>| {
                client.fetch_next("list".to_string());
            },
        )
        .unwrap();
    app.update();

    let _ = tx.send(());
    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<DedupeFeed, String>,
                &QueryPhase,
                &InfinitePages<DedupeFeed, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, p, pages)| k.key == "list" && *p == QueryPhase::Ready && pages.revision == 2)
    });

    assert_eq!(DEDUPE_CALLS.load(Ordering::Acquire), 2);
}

static FLAKY_PAGE_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

struct FlakyPageFeed;

fn fetch_flaky_page(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    let page = cursor.unwrap_or(1);
    if page == 2 {
        let attempt = FLAKY_PAGE_ATTEMPTS.fetch_add(1, Ordering::AcqRel) + 1;
        if attempt <= 2 {
            return Err(format!("page-2-boom-{attempt}"));
        }
    }
    Ok(InfinitePageOutput {
        page: vec![format!("{key}-p{page}-a"), format!("{key}-p{page}-b")],
        next_cursor: (page < 3).then_some(page + 1),
        prev_cursor: (page > 1).then_some(page - 1),
        total_hint: Some(6),
    })
}

#[test]
fn inline_page_failure_and_retry_preserve_already_loaded_items() {
    FLAKY_PAGE_ATTEMPTS.store(0, Ordering::Release);

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<FlakyPageFeed, String, u32, Vec<String>>::new(fetch_flaky_page)
            .with_policy(QueryPolicy {
                retry_max: 1,
                retry_base_ms: 100,
                retry_max_ms: 500,
                ..QueryPolicy::default()
            }),
    ));
    app.insert_resource(Clock::fake(40_000));

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FlakyPageFeed, String, u32, Vec<String>>| {
                client.fetch("commits".to_string());
            },
        )
        .unwrap();
    wait_until(&mut app, |world| {
        world
            .query::<(&InfiniteQueryKey<FlakyPageFeed, String>, &QueryPhase)>()
            .iter(world)
            .any(|(k, p)| k.key == "commits" && *p == QueryPhase::Ready)
    });

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FlakyPageFeed, String, u32, Vec<String>>| {
                client.fetch_next("commits".to_string());
            },
        )
        .unwrap();

    wait_until(&mut app, |world| {
        FLAKY_PAGE_ATTEMPTS.load(Ordering::Acquire) >= 1
            && world
                .query::<(
                    &InfiniteQueryKey<FlakyPageFeed, String>,
                    Option<&InfiniteInFlight>,
                )>()
                .iter(world)
                .any(|(k, in_flight)| k.key == "commits" && in_flight.is_none())
    });

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(150));

    wait_until(&mut app, |world| {
        world
            .query::<(&InfiniteQueryKey<FlakyPageFeed, String>, &QueryPhase)>()
            .iter(world)
            .any(|(k, p)| k.key == "commits" && *p == QueryPhase::Error)
    });

    let failed_snapshot = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<FlakyPageFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"commits".to_string())
            },
        )
        .unwrap()
        .unwrap();
    assert!(failed_snapshot.failed);
    assert_eq!(failed_snapshot.error.as_deref(), Some("page-2-boom-2"));
    assert_eq!(
        failed_snapshot.items,
        vec!["commits-p1-a".to_string(), "commits-p1-b".to_string()]
    );
    assert!(failed_snapshot.has_more);

    app.world_mut()
        .run_system_once(
            |mut client: InfiniteQueryClient<FlakyPageFeed, String, u32, Vec<String>>| {
                client.retry_failed("commits".to_string());
            },
        )
        .unwrap();

    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<FlakyPageFeed, String>,
                &QueryPhase,
                &InfinitePages<FlakyPageFeed, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, p, pages)| {
                k.key == "commits" && *p == QueryPhase::Ready && pages.pages.len() == 2
            })
    });

    let recovered = app
        .world_mut()
        .run_system_once(
            |client: InfiniteQueryClient<FlakyPageFeed, String, u32, Vec<String>>| {
                client.paged_snapshot(&"commits".to_string())
            },
        )
        .unwrap()
        .unwrap();
    assert!(!recovered.failed);
    assert_eq!(recovered.error, None);
    assert_eq!(
        recovered.items,
        vec![
            "commits-p1-a".to_string(),
            "commits-p1-b".to_string(),
            "commits-p2-a".to_string(),
            "commits-p2-b".to_string(),
        ]
    );
    assert!(recovered.has_more);
}
