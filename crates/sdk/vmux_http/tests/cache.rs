#![cfg(feature = "server")]

use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use http::header::{ETAG, IF_NONE_MATCH};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use tokio::sync::oneshot::Receiver;
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_http::{
    CacheEntryState, CacheInvalidationMode, CacheRevalidationRequested, CacheStoreResponse,
    CacheTags, Call, HttpServerSet, InvalidateCacheTag, ReplyChannel, Request, Responder, Response,
    ResponseCacheKey, ResponseCachePlugin, ResponseEtag,
};

#[derive(Resource, Default)]
struct OriginHits(u32);

#[derive(Resource, Default)]
struct CapturedRevalidations(Vec<CacheRevalidationRequested>);

fn origin_handler(mut hits: ResMut<OriginHits>, mut requests: Query<(&Call, &mut Responder)>) {
    for (call, mut responder) in &mut requests {
        if let Some(tx) = responder.tx.take() {
            hits.0 += 1;
            let body = format!("origin:{}:{}", hits.0, call.uri.path());
            let _ = tx.send(Response::from((StatusCode::OK, body)));
        }
    }
}

fn capture_revalidations(
    mut reader: MessageReader<CacheRevalidationRequested>,
    mut captured: ResMut<CapturedRevalidations>,
) {
    for msg in reader.read() {
        captured.0.push(msg.clone());
    }
}

fn spawn_get(
    app: &mut App,
    server: Entity,
    method: Method,
    uri: &str,
    headers: HeaderMap,
) -> Receiver<Response> {
    let channel = ReplyChannel::default();
    let request = Request {
        method,
        uri: uri.parse::<Uri>().expect("valid uri"),
        headers,
        body: Vec::new(),
        remote_addr: None,
    };
    app.world_mut()
        .spawn((ChildOf(server), Call(request), channel.responder));
    channel.receiver
}

#[test]
fn isr_tag_invalidation_stale_while_revalidate_and_repopulation() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<OriginHits>()
        .init_resource::<CapturedRevalidations>()
        .add_plugins((ResponseCachePlugin, ResponseCachePlugin))
        .add_systems(
            Update,
            (
                origin_handler.in_set(HttpServerSet::Serve),
                capture_revalidations.after(HttpServerSet::Serve),
            ),
        );

    let server = app.world_mut().spawn_empty().id();
    let blog_key = ResponseCacheKey {
        method: Method::GET,
        path: String::from("/blog/ecs"),
        query: None,
        vary: None,
    };
    let docs_key = ResponseCacheKey {
        method: Method::GET,
        path: String::from("/docs/overview"),
        query: None,
        vary: None,
    };

    app.world_mut().write_message(CacheStoreResponse {
        key: blog_key.clone(),
        tags: vec![String::from("blog"), String::from("post:ecs")],
        response: Response::from((StatusCode::OK, "v1-blog")),
        etag: None,
        max_age: Duration::from_secs(30),
        stale_while_revalidate: Duration::from_secs(120),
    });
    app.world_mut().write_message(CacheStoreResponse {
        key: docs_key,
        tags: vec![String::from("docs")],
        response: Response::from((StatusCode::OK, "v1-docs")),
        etag: None,
        max_age: Duration::from_secs(30),
        stale_while_revalidate: Duration::from_secs(120),
    });
    app.update();

    let mut rx = spawn_get(&mut app, server, Method::GET, "/blog/ecs", HeaderMap::new());
    app.update();
    let hit = rx.try_recv().expect("fresh hit");
    assert_eq!(hit.status, StatusCode::OK);
    assert_eq!(hit.body.as_ref(), b"v1-blog");
    assert_eq!(
        hit.headers.get("x-cache"),
        Some(&HeaderValue::from_static("HIT"))
    );
    assert_eq!(app.world().resource::<OriginHits>().0, 0);
    let etag_v1 = hit
        .headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("etag")
        .to_string();

    let mut cond = HeaderMap::new();
    cond.insert(
        IF_NONE_MATCH,
        HeaderValue::from_str(&etag_v1).expect("etag header"),
    );
    let mut rx_304 = spawn_get(&mut app, server, Method::GET, "/blog/ecs", cond);
    app.update();
    let not_mod = rx_304.try_recv().expect("304 response");
    assert_eq!(not_mod.status, StatusCode::NOT_MODIFIED);
    assert!(not_mod.body.as_ref().is_empty());

    let mut rx_head = spawn_get(
        &mut app,
        server,
        Method::HEAD,
        "/blog/ecs",
        HeaderMap::new(),
    );
    app.update();
    let head_resp = rx_head.try_recv().expect("head hit");
    assert_eq!(head_resp.status, StatusCode::OK);
    assert!(head_resp.body.as_ref().is_empty());

    app.world_mut().write_message(InvalidateCacheTag {
        tag: String::from("blog"),
        mode: CacheInvalidationMode::Stale,
    });
    app.update();

    let mut rx_docs = spawn_get(
        &mut app,
        server,
        Method::GET,
        "/docs/overview",
        HeaderMap::new(),
    );
    let mut rx_stale = spawn_get(&mut app, server, Method::GET, "/blog/ecs", HeaderMap::new());
    app.update();

    let docs_resp = rx_docs.try_recv().expect("docs still fresh");
    assert_eq!(
        docs_resp.headers.get("x-cache"),
        Some(&HeaderValue::from_static("HIT"))
    );
    let stale_resp = rx_stale.try_recv().expect("stale served immediately");
    assert_eq!(stale_resp.status, StatusCode::OK);
    assert_eq!(stale_resp.body.as_ref(), b"v1-blog");
    assert_eq!(
        stale_resp.headers.get("x-cache"),
        Some(&HeaderValue::from_static("STALE"))
    );
    assert_eq!(app.world().resource::<OriginHits>().0, 0);
    assert_eq!(app.world().resource::<CapturedRevalidations>().0.len(), 1);
    assert_eq!(
        app.world().resource::<CapturedRevalidations>().0[0].key,
        blog_key
    );

    let mut rx_reval = spawn_get(&mut app, server, Method::GET, "/blog/ecs", HeaderMap::new());
    app.update();
    let reval_resp = rx_reval
        .try_recv()
        .expect("revalidating served immediately");
    assert_eq!(reval_resp.body.as_ref(), b"v1-blog");
    assert_eq!(
        reval_resp.headers.get("x-cache"),
        Some(&HeaderValue::from_static("REVALIDATING"))
    );
    assert_eq!(app.world().resource::<CapturedRevalidations>().0.len(), 1);

    app.world_mut().write_message(CacheStoreResponse {
        key: blog_key,
        tags: vec![String::from("blog"), String::from("post:ecs")],
        response: Response::from((StatusCode::OK, "v2-blog")),
        etag: None,
        max_age: Duration::from_secs(30),
        stale_while_revalidate: Duration::from_secs(120),
    });
    app.update();

    let mut rx_fresh = spawn_get(&mut app, server, Method::GET, "/blog/ecs", HeaderMap::new());
    app.update();
    let fresh_v2 = rx_fresh.try_recv().expect("repopulated fresh");
    assert_eq!(fresh_v2.body.as_ref(), b"v2-blog");
    assert_eq!(
        fresh_v2.headers.get("x-cache"),
        Some(&HeaderValue::from_static("HIT"))
    );
    let etag_v2 = fresh_v2
        .headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("v2 etag");
    assert_ne!(etag_v1, etag_v2);
}

#[test]
fn ttl_expiration_and_hard_tag_purge_fall_through_to_origin() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<OriginHits>()
        .add_plugins(ResponseCachePlugin)
        .add_systems(Update, origin_handler.in_set(HttpServerSet::Serve));

    let server = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(CacheStoreResponse {
        key: ResponseCacheKey {
            method: Method::GET,
            path: String::from("/ttl"),
            query: None,
            vary: None,
        },
        tags: vec![String::from("timed")],
        response: Response::from((StatusCode::OK, "cached-ttl")),
        etag: Some(ResponseEtag(String::from("\"custom-v1\""))),
        max_age: Duration::from_secs(10),
        stale_while_revalidate: Duration::from_secs(20),
    });
    app.world_mut().write_message(CacheStoreResponse {
        key: ResponseCacheKey {
            method: Method::GET,
            path: String::from("/purged"),
            query: None,
            vary: None,
        },
        tags: vec![String::from("ephemeral")],
        response: Response::from((StatusCode::OK, "cached-purged")),
        etag: None,
        max_age: Duration::from_secs(60),
        stale_while_revalidate: Duration::from_secs(60),
    });
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(15)));
    app.update();
    let ttl_state = app
        .world_mut()
        .query::<(&CacheTags, &CacheEntryState)>()
        .iter(app.world())
        .find(|(tags, _)| tags.0.iter().any(|t| t == "timed"))
        .map(|(_, state)| *state);
    assert_eq!(ttl_state, Some(CacheEntryState::Stale));

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(20)));
    app.update();
    let mut rx_miss = spawn_get(&mut app, server, Method::GET, "/ttl", HeaderMap::new());
    app.update();
    let miss_resp = rx_miss.try_recv().expect("expired miss");
    assert_eq!(miss_resp.body.as_ref(), b"origin:1:/ttl");

    app.world_mut().write_message(InvalidateCacheTag {
        tag: String::from("ephemeral"),
        mode: CacheInvalidationMode::Purge,
    });
    app.update();
    let mut rx_purged = spawn_get(&mut app, server, Method::GET, "/purged", HeaderMap::new());
    app.update();
    let purged_resp = rx_purged.try_recv().expect("purged miss");
    assert_eq!(purged_resp.body.as_ref(), b"origin:2:/purged");
}
