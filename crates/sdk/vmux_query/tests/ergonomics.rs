use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_job::JobsPlugin;
use vmux_query::cache::{QueryCacheClient, QueryCachePlugin, QueryFetchPending};
use vmux_query::{
    InfinitePageOutput, InfinitePages, InfiniteQueryClient, InfiniteQueryKey, InfiniteQueryPlugin,
    InfiniteQuerySubscription, MutationPhase, MutationPlugin, MutationRecord, MutationRequest,
    QueryInvalidateTag, QueryKey, QueryPhase, QueryPlugin, QueryPolicy, QueryRuntimePlugin,
    QuerySnapshot, QuerySubscription,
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
            "timed out waiting for query condition"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct AutoRuntimeQuery;

fn fetch_auto(key: u32) -> Result<String, String> {
    Ok(format!("auto-{key}"))
}

#[test]
fn query_plugin_auto_registers_runtime_and_subscription_from_key_needs_no_phantom_data() {
    let mut app = App::new();
    app.add_plugins(QueryPlugin::for_query(AutoRuntimeQuery, fetch_auto));
    app.insert_resource(Clock::fake(1_000));

    assert!(app.is_plugin_added::<QueryRuntimePlugin>());
    assert!(app.is_plugin_added::<TimePlugin>());
    assert!(app.is_plugin_added::<JobsPlugin>());

    app.world_mut()
        .spawn(QuerySubscription::<AutoRuntimeQuery, _>::from(42_u32));

    wait_until(&mut app, |world| {
        world
            .query::<(
                &QueryKey<AutoRuntimeQuery, u32>,
                &QueryPhase,
                &QuerySnapshot<AutoRuntimeQuery, String>,
            )>()
            .iter(world)
            .any(|(k, phase, snap)| {
                k.key == 42
                    && *phase == QueryPhase::Ready
                    && snap.data.as_deref() == Some("auto-42")
            })
    });
}

static CRATE_CALLS: AtomicUsize = AtomicUsize::new(0);

struct CrateInfoQuery;

fn fetch_crate_info(key: String) -> Result<String, String> {
    let count = CRATE_CALLS.fetch_add(1, Ordering::AcqRel) + 1;
    Ok(format!("{key}-v{count}"))
}

fn crate_tags(key: &String) -> Vec<String> {
    vec!["crates".to_string(), format!("crate:{key}")]
}

#[test]
fn query_plugin_for_query_applies_tags_policy_and_invalidates_cleanly() {
    CRATE_CALLS.store(0, Ordering::Release);
    let mut app = App::new();
    app.add_plugins(
        QueryPlugin::for_query(CrateInfoQuery, fetch_crate_info)
            .with_policy(QueryPolicy {
                stale_ms: 5_000,
                gc_ms: 10_000,
                retry_max: 0,
                ..QueryPolicy::default()
            })
            .with_tags(crate_tags),
    );
    app.insert_resource(Clock::fake(2_000));

    let key_component = QueryKey::<CrateInfoQuery, _>::from("vmux_query".to_string());
    assert_eq!(key_component.key, "vmux_query");

    app.world_mut()
        .spawn(QuerySubscription::<CrateInfoQuery, _>::from(
            "vmux_query".to_string(),
        ));

    wait_until(&mut app, |world| {
        world
            .query::<(
                &QueryKey<CrateInfoQuery, String>,
                &QueryPhase,
                &QuerySnapshot<CrateInfoQuery, String>,
            )>()
            .iter(world)
            .any(|(k, phase, snap)| {
                k.key == "vmux_query"
                    && *phase == QueryPhase::Ready
                    && snap.revision == 1
                    && snap.data.as_deref() == Some("vmux_query-v1")
            })
    });

    app.world_mut()
        .write_message(QueryInvalidateTag::from("crate:vmux_query"));

    wait_until(&mut app, |world| {
        world
            .query::<(
                &QueryKey<CrateInfoQuery, String>,
                &QueryPhase,
                &QuerySnapshot<CrateInfoQuery, String>,
            )>()
            .iter(world)
            .any(|(k, phase, snap)| {
                k.key == "vmux_query"
                    && *phase == QueryPhase::Ready
                    && snap.revision == 2
                    && snap.data.as_deref() == Some("vmux_query-v2")
            })
    });
}

static FEED_CALLS: AtomicUsize = AtomicUsize::new(0);

struct FeedQuery;

fn fetch_feed_page(
    key: String,
    cursor: Option<u32>,
) -> Result<InfinitePageOutput<Vec<String>, u32>, String> {
    let generation = FEED_CALLS.fetch_add(1, Ordering::AcqRel) + 1;
    let page = cursor.unwrap_or(1);
    Ok(InfinitePageOutput {
        page: vec![format!("{key}-p{page}-g{generation}")],
        next_cursor: (page < 3).then_some(page + 1),
        prev_cursor: (page > 1).then_some(page - 1),
        total_hint: Some(3),
    })
}

fn feed_tags(key: &String) -> Vec<String> {
    vec![format!("feed:{key}")]
}

#[test]
fn infinite_query_for_query_auto_registers_runtime_pages_and_invalidates() {
    FEED_CALLS.store(0, Ordering::Release);
    let mut app = App::new();
    app.add_plugins(
        InfiniteQueryPlugin::for_query(FeedQuery, fetch_feed_page).with_tags(feed_tags),
    );
    app.insert_resource(Clock::fake(3_000));

    let key_component = InfiniteQueryKey::<FeedQuery, _>::from("timeline".to_string());
    assert_eq!(key_component.key, "timeline");

    app.world_mut()
        .spawn(InfiniteQuerySubscription::<FeedQuery, _>::from(
            "timeline".to_string(),
        ));

    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<FeedQuery, String>,
                &QueryPhase,
                &InfinitePages<FeedQuery, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, phase, pages)| {
                k.key == "timeline" && *phase == QueryPhase::Ready && pages.pages.len() == 1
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
        world
            .query::<(
                &InfiniteQueryKey<FeedQuery, String>,
                &QueryPhase,
                &InfinitePages<FeedQuery, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, phase, pages)| {
                k.key == "timeline" && *phase == QueryPhase::Ready && pages.pages.len() == 2
            })
    });

    app.world_mut()
        .write_message(QueryInvalidateTag::from("feed:timeline"));

    wait_until(&mut app, |world| {
        world
            .query::<(
                &InfiniteQueryKey<FeedQuery, String>,
                &QueryPhase,
                &InfinitePages<FeedQuery, Vec<String>, u32>,
            )>()
            .iter(world)
            .any(|(k, phase, pages)| {
                k.key == "timeline" && *phase == QueryPhase::Ready && pages.revision == 3
            })
    });
}

struct AutoMutation;

fn run_auto_mutation(input: u32) -> Result<String, String> {
    Ok(format!("mutated-{input}"))
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey(String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct CacheVal(String);

fn resolve_cache(
    pending: Query<(Entity, &CacheKey), Added<QueryFetchPending<CacheVal>>>,
    mut commands: Commands,
) {
    for (entity, key) in &pending {
        commands
            .entity(entity)
            .insert(CacheVal(format!("cached:{}", key.0)));
    }
}

#[test]
fn mutation_plugin_and_cache_plugin_auto_register_runtime() {
    let mut mutation_app = App::new();
    mutation_app.add_plugins(MutationPlugin::for_mutation(
        AutoMutation,
        run_auto_mutation,
    ));
    assert!(mutation_app.is_plugin_added::<QueryRuntimePlugin>());
    mutation_app
        .world_mut()
        .write_message(MutationRequest::<AutoMutation, u32>::from(9_u32));
    wait_until(&mut mutation_app, |world| {
        world
            .query::<(&MutationPhase, &MutationRecord<AutoMutation, u32, String>)>()
            .iter(world)
            .any(|(phase, rec)| {
                *phase == MutationPhase::Succeeded && rec.output.as_deref() == Some("mutated-9")
            })
    });

    let mut cache_app = App::new();
    cache_app
        .add_plugins(QueryCachePlugin::<CacheKey, CacheVal>::default())
        .add_systems(Update, resolve_cache);
    assert!(cache_app.is_plugin_added::<QueryRuntimePlugin>());
    cache_app
        .world_mut()
        .run_system_once(|mut client: QueryCacheClient<CacheKey, CacheVal>| {
            client.fetch(CacheKey("hello".into()));
        })
        .unwrap();
    cache_app.update();
    cache_app.update();
    let val = cache_app
        .world_mut()
        .run_system_once(|client: QueryCacheClient<CacheKey, CacheVal>| {
            client.data(&CacheKey("hello".into())).cloned()
        })
        .unwrap();
    assert_eq!(val, Some(CacheVal("cached:hello".into())));
}
