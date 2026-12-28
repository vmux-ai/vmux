#![cfg(feature = "server")]

use std::net::SocketAddr;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE,
    ACCESS_CONTROL_REQUEST_HEADERS, ACCESS_CONTROL_REQUEST_METHOD, CACHE_CONTROL, COOKIE, ETAG,
    IF_NONE_MATCH, ORIGIN, REFERER, RETRY_AFTER, SET_COOKIE, VARY,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use tokio::sync::oneshot::Receiver;
use vmux_ecs::time::Clock;
use vmux_http::{
    CacheControlPolicy, CookieSameSite, CorsPolicy, CsrfPolicy, HttpCall, HttpReplyChannel,
    HttpRequest, HttpResponder, HttpResponse, HttpServerSet, MiddlewarePlugin, OutboundResponse,
    RateLimitBucket, RateLimitPolicy, RouteScope, SessionCookieHeader, SessionCookiePolicy,
    SessionCookieValue,
};

fn spawn_request(
    app: &mut App,
    server: Entity,
    method: Method,
    uri: &str,
    headers: HeaderMap,
    remote_addr: Option<SocketAddr>,
) -> Receiver<HttpResponse> {
    let channel = HttpReplyChannel::default();
    let request = HttpRequest {
        method,
        uri: uri.parse::<Uri>().expect("valid uri"),
        headers,
        body: Vec::new(),
        remote_addr,
    };
    app.world_mut()
        .spawn((ChildOf(server), HttpCall(request), channel.responder));
    channel.receiver
}

fn echo_outbound_handler(
    requests: Query<(Entity, &HttpCall, &HttpResponder), Without<OutboundResponse>>,
    mut commands: Commands,
) {
    for (entity, call, responder) in &requests {
        if responder.tx.is_none() {
            continue;
        }
        let body = format!("ok:{}:{}", call.method.as_str(), call.uri.path());
        let response = HttpResponse::text(StatusCode::OK, body);
        commands.entity(entity).insert(OutboundResponse(response));
    }
}

#[test]
fn cors_preflight_and_response_headers() {
    let mut app = App::new();
    app.add_plugins((MiddlewarePlugin, MiddlewarePlugin))
        .add_systems(Update, echo_outbound_handler.in_set(HttpServerSet::Serve));

    let server = app
        .world_mut()
        .spawn(CorsPolicy {
            allowed_origins: vec![String::from("https://app.vmux.ai")],
            allowed_methods: vec![Method::GET, Method::POST],
            allowed_headers: vec![String::from("Authorization"), String::from("Content-Type")],
            exposed_headers: vec![String::from("X-Request-Id")],
            allow_credentials: true,
            max_age_secs: Some(600),
        })
        .id();

    let mut headers = HeaderMap::new();
    headers.insert(ORIGIN, HeaderValue::from_static("https://app.vmux.ai"));
    headers.insert(
        ACCESS_CONTROL_REQUEST_METHOD,
        HeaderValue::from_static("POST"),
    );
    headers.insert(
        ACCESS_CONTROL_REQUEST_HEADERS,
        HeaderValue::from_static("authorization, content-type"),
    );
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::OPTIONS,
        "/api/items",
        headers,
        None,
    );
    app.update();
    let preflight = rx.try_recv().expect("preflight response");
    assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        preflight.headers().get(ACCESS_CONTROL_ALLOW_ORIGIN),
        Some(&HeaderValue::from_static("https://app.vmux.ai"))
    );
    assert_eq!(
        preflight.headers().get(ACCESS_CONTROL_ALLOW_METHODS),
        Some(&HeaderValue::from_static("GET, POST"))
    );
    assert_eq!(
        preflight.headers().get(ACCESS_CONTROL_ALLOW_HEADERS),
        Some(&HeaderValue::from_static("Authorization, Content-Type"))
    );
    assert_eq!(
        preflight.headers().get(ACCESS_CONTROL_ALLOW_CREDENTIALS),
        Some(&HeaderValue::from_static("true"))
    );
    assert_eq!(
        preflight.headers().get(ACCESS_CONTROL_MAX_AGE),
        Some(&HeaderValue::from_static("600"))
    );

    let mut bad_origin = HeaderMap::new();
    bad_origin.insert(ORIGIN, HeaderValue::from_static("https://evil.example"));
    bad_origin.insert(
        ACCESS_CONTROL_REQUEST_METHOD,
        HeaderValue::from_static("GET"),
    );
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::OPTIONS,
        "/api/items",
        bad_origin,
        None,
    );
    app.update();
    assert_eq!(
        rx.try_recv().expect("rejected").status(),
        StatusCode::FORBIDDEN
    );

    let mut bad_header = HeaderMap::new();
    bad_header.insert(ORIGIN, HeaderValue::from_static("https://app.vmux.ai"));
    bad_header.insert(
        ACCESS_CONTROL_REQUEST_METHOD,
        HeaderValue::from_static("GET"),
    );
    bad_header.insert(
        ACCESS_CONTROL_REQUEST_HEADERS,
        HeaderValue::from_static("X-Forbidden"),
    );
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::OPTIONS,
        "/api/items",
        bad_header,
        None,
    );
    app.update();
    assert_eq!(
        rx.try_recv().expect("rejected").status(),
        StatusCode::FORBIDDEN
    );

    let mut get_headers = HeaderMap::new();
    get_headers.insert(ORIGIN, HeaderValue::from_static("https://app.vmux.ai"));
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::GET,
        "/api/items",
        get_headers,
        None,
    );
    app.update();
    let actual = rx.try_recv().expect("actual response");
    assert_eq!(actual.status(), StatusCode::OK);
    assert_eq!(actual.body(), b"ok:GET:/api/items");
    assert_eq!(
        actual.headers().get(ACCESS_CONTROL_ALLOW_ORIGIN),
        Some(&HeaderValue::from_static("https://app.vmux.ai"))
    );
    assert_eq!(
        actual.headers().get(ACCESS_CONTROL_EXPOSE_HEADERS),
        Some(&HeaderValue::from_static("X-Request-Id"))
    );
    assert_eq!(
        actual.headers().get(ACCESS_CONTROL_ALLOW_CREDENTIALS),
        Some(&HeaderValue::from_static("true"))
    );
    assert!(actual.headers().get(VARY).is_some());
}

#[test]
fn csrf_validates_origin_referer_double_submit_and_exemptions() {
    let mut app = App::new();
    app.add_plugins(MiddlewarePlugin)
        .add_systems(Update, echo_outbound_handler.in_set(HttpServerSet::Serve));

    let server = app
        .world_mut()
        .spawn(CsrfPolicy {
            allowed_origins: vec![String::from("https://vmux.ai")],
            require_origin: true,
            require_double_submit: true,
            cookie_name: String::from("csrf_tok"),
            header_name: String::from("x-csrf-token"),
            exempt_paths: vec![String::from("/webhooks")],
        })
        .id();

    let mut rx = spawn_request(
        &mut app,
        server,
        Method::GET,
        "/items",
        HeaderMap::new(),
        None,
    );
    app.update();
    assert_eq!(rx.try_recv().expect("get allowed").status(), StatusCode::OK);

    let mut rx = spawn_request(
        &mut app,
        server,
        Method::POST,
        "/items",
        HeaderMap::new(),
        None,
    );
    app.update();
    assert_eq!(
        rx.try_recv().expect("missing origin").status(),
        StatusCode::FORBIDDEN
    );

    let mut bad_token = HeaderMap::new();
    bad_token.insert(ORIGIN, HeaderValue::from_static("https://vmux.ai"));
    bad_token.insert(
        COOKIE,
        HeaderValue::from_static("other=1; csrf_tok=secret123"),
    );
    bad_token.insert("x-csrf-token", HeaderValue::from_static("wrong9999"));
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::DELETE,
        "/items/1",
        bad_token,
        None,
    );
    app.update();
    assert_eq!(
        rx.try_recv().expect("bad double submit").status(),
        StatusCode::FORBIDDEN
    );

    let mut valid_referer = HeaderMap::new();
    valid_referer.insert(
        REFERER,
        HeaderValue::from_static("https://vmux.ai/settings?tab=1"),
    );
    valid_referer.insert(COOKIE, HeaderValue::from_static("csrf_tok=secret123"));
    valid_referer.insert("x-csrf-token", HeaderValue::from_static("secret123"));
    let mut rx = spawn_request(
        &mut app,
        server,
        Method::PATCH,
        "/items/1",
        valid_referer,
        None,
    );
    app.update();
    assert_eq!(rx.try_recv().expect("valid csrf").status(), StatusCode::OK);

    let mut rx = spawn_request(
        &mut app,
        server,
        Method::POST,
        "/webhooks/stripe",
        HeaderMap::new(),
        None,
    );
    app.update();
    assert_eq!(
        rx.try_recv().expect("exempt webhook").status(),
        StatusCode::OK
    );
}

#[test]
fn rate_limit_tracks_canonical_buckets_returns_429_and_prunes_on_window_expiry() {
    let clock = Clock::fake(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins(MiddlewarePlugin)
        .add_systems(Update, echo_outbound_handler.in_set(HttpServerSet::Serve));

    let server = app
        .world_mut()
        .spawn(RateLimitPolicy {
            max_requests: 2,
            window: Duration::from_secs(10),
            key_header: Some(String::from("x-api-key")),
            policy_id: String::from("api"),
        })
        .id();

    let mut h_a = HeaderMap::new();
    h_a.insert("x-api-key", HeaderValue::from_static("client-a"));
    let mut h_b = HeaderMap::new();
    h_b.insert("x-api-key", HeaderValue::from_static("client-b"));

    let mut r1 = spawn_request(&mut app, server, Method::GET, "/v1", h_a.clone(), None);
    let mut r2 = spawn_request(&mut app, server, Method::GET, "/v1", h_a.clone(), None);
    let mut r3 = spawn_request(&mut app, server, Method::GET, "/v1", h_a.clone(), None);
    let mut rb = spawn_request(&mut app, server, Method::GET, "/v1", h_b, None);
    app.update();

    let resp1 = r1.try_recv().expect("r1");
    let resp2 = r2.try_recv().expect("r2");
    let resp3 = r3.try_recv().expect("r3");
    let resp_b = rb.try_recv().expect("rb");
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(resp2.status(), StatusCode::OK);
    assert_eq!(resp3.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        resp3.headers().get(RETRY_AFTER),
        Some(&HeaderValue::from_static("10"))
    );
    assert_eq!(
        resp3.headers().get("x-ratelimit-remaining"),
        Some(&HeaderValue::from_static("0"))
    );
    assert_eq!(resp_b.status(), StatusCode::OK);

    let bucket_count = app
        .world_mut()
        .query::<&RateLimitBucket>()
        .iter(app.world())
        .count();
    assert_eq!(bucket_count, 2);

    clock.advance(Duration::from_secs(10));
    app.update();
    let remaining_buckets = app
        .world_mut()
        .query::<&RateLimitBucket>()
        .iter(app.world())
        .count();
    assert_eq!(remaining_buckets, 0);

    let mut r4 = spawn_request(&mut app, server, Method::GET, "/v1", h_a, None);
    app.update();
    assert_eq!(
        r4.try_recv().expect("allowed after reset").status(),
        StatusCode::OK
    );
}

fn login_handler(
    requests: Query<(Entity, &HttpCall, &HttpResponder), Without<OutboundResponse>>,
    mut commands: Commands,
) {
    for (entity, call, responder) in &requests {
        if responder.tx.is_none() {
            continue;
        }
        if call.uri.path() == "/login" {
            commands.entity(entity).insert((
                OutboundResponse(HttpResponse::text(StatusCode::OK, "logged-in")),
                SessionCookieValue {
                    value: String::from("tok_abc123"),
                    max_age_override: None,
                },
            ));
        }
    }
}

#[test]
fn session_cookie_formatting_sanitization_and_attachment() {
    let policy = SessionCookiePolicy {
        name: String::from("sid"),
        path: String::from("/"),
        domain: Some(String::from("vmux.ai")),
        max_age: Some(Duration::from_secs(3600)),
        http_only: true,
        secure: true,
        same_site: CookieSameSite::Strict,
    };
    let formatted = String::from(SessionCookieHeader {
        policy: &policy,
        value: "abc\r\n;evil=1",
        max_age_override: None,
    });
    assert_eq!(
        formatted,
        "sid=abcevil=1; Path=/; Domain=vmux.ai; Max-Age=3600; HttpOnly; Secure; SameSite=Strict"
    );

    let mut app = App::new();
    app.add_plugins(MiddlewarePlugin)
        .add_systems(Update, login_handler.in_set(HttpServerSet::Serve));
    let server = app.world_mut().spawn(policy).id();

    let mut rx = spawn_request(
        &mut app,
        server,
        Method::POST,
        "/login",
        HeaderMap::new(),
        None,
    );
    app.update();
    let resp = rx.try_recv().expect("login response");
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp
        .headers()
        .get(SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .expect("set-cookie header");
    assert!(cookie.contains("sid=tok_abc123"));
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("Secure"));
    assert!(cookie.contains("SameSite=Strict"));
    assert!(cookie.contains("Max-Age=3600"));
}

#[test]
fn cache_control_etag_and_304_not_modified_with_route_scope_override() {
    let policy = CacheControlPolicy {
        public: true,
        no_cache: false,
        no_store: false,
        must_revalidate: true,
        max_age: Some(Duration::from_secs(60)),
        s_maxage: Some(Duration::from_secs(300)),
        stale_while_revalidate: Some(Duration::from_secs(600)),
        immutable: false,
        enable_etag: true,
    };
    assert_eq!(
        String::from(&policy),
        "public, max-age=60, s-maxage=300, stale-while-revalidate=600, must-revalidate"
    );

    let mut app = App::new();
    app.add_plugins(MiddlewarePlugin)
        .add_systems(Update, echo_outbound_handler.in_set(HttpServerSet::Serve));

    let server = app.world_mut().spawn(policy).id();
    app.world_mut().spawn((
        ChildOf(server),
        RouteScope {
            path_prefix: String::from("/private"),
            methods: Vec::new(),
        },
        CacheControlPolicy {
            no_store: true,
            enable_etag: false,
            ..Default::default()
        },
    ));

    let mut rx = spawn_request(
        &mut app,
        server,
        Method::GET,
        "/docs/intro",
        HeaderMap::new(),
        None,
    );
    app.update();
    let first = rx.try_recv().expect("first response");
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("etag present")
        .to_string();
    assert_eq!(
        first.headers().get(CACHE_CONTROL),
        Some(&HeaderValue::from_static(
            "public, max-age=60, s-maxage=300, stale-while-revalidate=600, must-revalidate"
        ))
    );

    let mut cond_headers = HeaderMap::new();
    cond_headers.insert(
        IF_NONE_MATCH,
        HeaderValue::from_str(&format!("W/{etag}")).expect("valid header"),
    );
    let mut rx2 = spawn_request(
        &mut app,
        server,
        Method::GET,
        "/docs/intro",
        cond_headers,
        None,
    );
    app.update();
    let second = rx2.try_recv().expect("conditional response");
    assert_eq!(second.status(), StatusCode::NOT_MODIFIED);
    assert!(second.body().is_empty());
    assert_eq!(
        second.headers().get(ETAG).and_then(|v| v.to_str().ok()),
        Some(etag.as_str())
    );

    let mut rx3 = spawn_request(
        &mut app,
        server,
        Method::GET,
        "/private/account",
        HeaderMap::new(),
        None,
    );
    app.update();
    let private_resp = rx3.try_recv().expect("private response");
    assert_eq!(
        private_resp.headers().get(CACHE_CONTROL),
        Some(&HeaderValue::from_static("no-store"))
    );
    assert!(private_resp.headers().get(ETAG).is_none());
}
