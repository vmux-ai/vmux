use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::{ChildOf, On, ResMut, Resource};
use bevy_ecs::system::RunSystemOnce;
use tokio::sync::oneshot;
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::time::Clock;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter, UiSurface};

use super::ops::TOKEN_HEADER;
use super::{WebSessionConfig, WebSessionOps, WebSessionOutbox, WebSessionPlugin};
use crate::{
    HeaderName, HeaderValue, HttpCall, HttpRequest, HttpResponder, HttpResponse, HttpServer,
    HttpServerPlugin, Method, StatusCode, TokioRuntimePlugin,
};

#[vmux_api::ui_state(Default, Eq)]
struct BridgeTestState {
    value: i32,
}

#[vmux_api::ui_event(Eq)]
struct BridgeBumpEvent {
    delta: i32,
}

#[derive(Resource, Default)]
struct Total(i32);

fn on_bump(
    trigger: On<UiEvent<BridgeBumpEvent>>,
    mut total: ResMut<Total>,
    mut writer: UiStateWriter<BridgeTestState>,
) {
    total.0 += trigger.event().delta;
    writer.push(trigger.event().page, BridgeTestState { value: total.0 });
}

fn spawn_http(
    app: &mut App,
    method: Method,
    uri: &str,
    headers: http::HeaderMap,
    body: Vec<u8>,
) -> oneshot::Receiver<HttpResponse> {
    let (tx, rx) = oneshot::channel();
    app.world_mut().spawn((
        HttpCall(HttpRequest {
            method,
            uri: uri.parse().unwrap(),
            headers,
            body,
            remote_addr: Some("127.0.0.1:42424".parse().unwrap()),
        }),
        HttpResponder { tx: Some(tx) },
    ));
    rx
}

fn send_http(
    app: &mut App,
    method: Method,
    uri: &str,
    headers: http::HeaderMap,
    body: Vec<u8>,
) -> HttpResponse {
    let mut rx = spawn_http(app, method, uri, headers, body);
    app.update();
    rx.try_recv().expect("bridge must answer request")
}

fn authed_headers(token: &str, origin: Option<&str>) -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::HOST,
        HeaderValue::from_static("127.0.0.1:3030"),
    );
    headers.insert(
        HeaderName::from_static(TOKEN_HEADER),
        HeaderValue::from_str(token).unwrap(),
    );
    if let Some(origin) = origin {
        headers.insert(http::header::ORIGIN, HeaderValue::from_str(origin).unwrap());
    }
    headers
}

#[test]
fn http_bridge_enforces_token_host_origin_and_round_trips_events() {
    let mut app = App::new();
    app.add_plugins((
        TokioRuntimePlugin::default(),
        HttpServerPlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        UiPlugin::<BridgeTestState, BridgeBumpEvent>::default(),
        WebSessionPlugin,
    ))
    .init_resource::<Total>()
    .add_observer(on_bump);
    let page = app
        .world_mut()
        .spawn(
            UiSurface::new(
                "http://127.0.0.1:3030/",
                "JS Bridge Test",
                &[
                    BridgeTestState::PERMISSION,
                    BridgeBumpEvent::PERMISSION,
                    PageReady::PERMISSION,
                ],
            )
            .json(),
        )
        .id();
    let mut bridge = WebSessionOps::create(page, "http://127.0.0.1:3030/");
    bridge.allowed_origins.push("http://localhost:5173".into());
    let token = bridge.token.clone();
    app.world_mut().spawn((bridge, WebSessionOutbox::default()));
    app.world_mut()
        .run_system_once(move |mut writer: UiStateWriter<BridgeTestState>| {
            writer.push(page, BridgeTestState { value: 1 });
        })
        .unwrap();
    app.update();

    let mut no_token = http::HeaderMap::new();
    no_token.insert(
        http::header::HOST,
        HeaderValue::from_static("127.0.0.1:3030"),
    );
    let unauth = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0",
        no_token,
        Vec::new(),
    );
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let evil_origin = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0",
        authed_headers(&token, Some("https://evil.example")),
        Vec::new(),
    );
    assert_eq!(evil_origin.status(), StatusCode::FORBIDDEN);
    assert!(
        evil_origin
            .headers()
            .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );

    let mut rebind_headers = authed_headers(&token, None);
    rebind_headers.insert(
        http::header::HOST,
        HeaderValue::from_static("evil.example:3030"),
    );
    let rebind = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0",
        rebind_headers,
        Vec::new(),
    );
    assert_eq!(rebind.status(), StatusCode::FORBIDDEN);

    let poll1 = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0",
        authed_headers(&token, Some("http://localhost:5173")),
        Vec::new(),
    );
    assert_eq!(poll1.status(), StatusCode::OK);
    assert_eq!(
        poll1
            .headers()
            .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap(),
        "http://localhost:5173"
    );
    assert_eq!(
        poll1.headers().get(http::header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    let parsed1: serde_json::Value = serde_json::from_slice(poll1.body()).unwrap();
    assert_eq!(parsed1["cursor"], 1);
    assert_eq!(parsed1["frames"][0]["payload"]["value"], 1);

    let ev_body = serde_json::to_vec(&serde_json::json!({
        "id": BridgeBumpEvent::id(),
        "payload": { "delta": 4 }
    }))
    .unwrap();
    let post = send_http(
        &mut app,
        Method::POST,
        "/__vmux/ui/event",
        authed_headers(&token, Some("http://127.0.0.1:3030")),
        ev_body,
    );
    assert_eq!(post.status(), StatusCode::OK);
    assert_eq!(app.world().resource::<Total>().0, 4);

    let poll2 = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=1",
        authed_headers(&token, None),
        Vec::new(),
    );
    assert!(
        poll2
            .headers()
            .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
    let parsed2: serde_json::Value = serde_json::from_slice(poll2.body()).unwrap();
    assert_eq!(parsed2["cursor"], 2);
    assert_eq!(parsed2["reset"], false);
    assert!(parsed2["epoch"].as_str().is_some_and(|e| !e.is_empty()));
    assert_eq!(parsed2["frames"][0]["kind"], "updates");
    assert_eq!(parsed2["frames"][0]["payload"][0]["value"], 4);

    let reset_poll = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=99",
        authed_headers(&token, None),
        Vec::new(),
    );
    let reset_parsed: serde_json::Value = serde_json::from_slice(reset_poll.body()).unwrap();
    assert_eq!(reset_parsed["reset"], true);

    let other_server = app.world_mut().spawn_empty().id();
    let (other_tx, mut other_rx) = oneshot::channel();
    app.world_mut().spawn((
        ChildOf(other_server),
        HttpCall(HttpRequest {
            method: Method::POST,
            uri: "/__vmux/ui/event".parse().unwrap(),
            headers: authed_headers(&token, None),
            body: serde_json::to_vec(&serde_json::json!({
                "id": BridgeBumpEvent::id(),
                "payload": { "delta": 100 }
            }))
            .unwrap(),
            remote_addr: Some("127.0.0.1:42424".parse().unwrap()),
        }),
        HttpResponder { tx: Some(other_tx) },
    ));
    app.update();
    assert!(other_rx.try_recv().is_err());
    assert_eq!(app.world().resource::<Total>().0, 4);
}

#[test]
fn http_bridge_long_poll_wakes_on_emit_and_times_out_on_deadline() {
    let mut app = App::new();
    app.add_plugins((
        TokioRuntimePlugin::default(),
        HttpServerPlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        UiPlugin::<BridgeTestState, BridgeBumpEvent>::default(),
        WebSessionPlugin,
    ))
    .insert_resource(Clock::fake(1_000));
    let page = app
        .world_mut()
        .spawn(
            UiSurface::new(
                "http://127.0.0.1:3030/",
                "Long Poll Test",
                &[BridgeTestState::PERMISSION, PageReady::PERMISSION],
            )
            .json(),
        )
        .id();
    let bridge = WebSessionOps::create(page, "http://127.0.0.1:3030/");
    let token = bridge.token.clone();
    app.world_mut().spawn((bridge, WebSessionOutbox::default()));

    let mut waiting_rx = spawn_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0&wait_ms=5000",
        authed_headers(&token, None),
        Vec::new(),
    );
    app.update();
    assert!(waiting_rx.try_recv().is_err());

    app.world_mut()
        .run_system_once(move |mut writer: UiStateWriter<BridgeTestState>| {
            writer.push(page, BridgeTestState { value: 42 });
        })
        .unwrap();
    app.update();
    let pushed = waiting_rx.try_recv().expect("long poll must wake on emit");
    assert_eq!(pushed.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(pushed.body()).unwrap();
    assert_eq!(body["cursor"], 1);
    assert_eq!(body["frames"][0]["payload"]["value"], 42);

    let mut timeout_rx = spawn_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=1&wait_ms=2000",
        authed_headers(&token, None),
        Vec::new(),
    );
    app.update();
    assert!(timeout_rx.try_recv().is_err());

    app.world()
        .resource::<Clock>()
        .advance(Duration::from_millis(2001));
    app.update();
    let timed_out = timeout_rx
        .try_recv()
        .expect("long poll must reply on deadline");
    assert_eq!(timed_out.status(), StatusCode::OK);
    let empty: serde_json::Value = serde_json::from_slice(timed_out.body()).unwrap();
    assert_eq!(empty["cursor"], 1);
    assert_eq!(empty["frames"].as_array().unwrap().len(), 0);
}

#[test]
fn http_bridge_enforces_strict_host_remote_cors_waiter_cap_and_shutdown_drain() {
    let mut app = App::new();
    app.add_plugins((
        TokioRuntimePlugin::default(),
        HttpServerPlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        UiPlugin::<BridgeTestState, BridgeBumpEvent>::default(),
        WebSessionPlugin,
    ))
    .insert_resource(Clock::fake(1_000));
    let page = app
        .world_mut()
        .spawn(
            UiSurface::new(
                "http://127.0.0.1:3030/",
                "Hardening Test",
                &[BridgeTestState::PERMISSION, PageReady::PERMISSION],
            )
            .json(),
        )
        .id();
    let bridge = WebSessionOps::create(page, "http://127.0.0.1:3030/");
    let token = bridge.token.clone();
    let bridge_entity = app
        .world_mut()
        .spawn((bridge, WebSessionOutbox::default()))
        .id();

    for bad_host in ["[::1].evil.com", "localhost:80@evil.com", "127.0.0.1:99999"] {
        let mut headers = authed_headers(&token, None);
        headers.insert(http::header::HOST, HeaderValue::from_str(bad_host).unwrap());
        let resp = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0",
            headers,
            Vec::new(),
        );
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "host={bad_host}");
    }

    let mut parked = Vec::new();
    for _ in 0..16 {
        parked.push(spawn_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0&wait_ms=5000",
            authed_headers(&token, None),
            Vec::new(),
        ));
    }
    app.update();
    for rx in &mut parked {
        assert!(rx.try_recv().is_err());
    }
    let overflow = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0&wait_ms=5000",
        authed_headers(&token, None),
        Vec::new(),
    );
    assert_eq!(overflow.status(), StatusCode::TOO_MANY_REQUESTS);

    app.world_mut().run_schedule(vmux_ecs::Shutdown);
    for mut rx in parked {
        let resp = rx.try_recv().expect("shutdown must drain parked long-poll");
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let mut bridge_mut = app
        .world_mut()
        .get_mut::<super::WebSession>(bridge_entity)
        .unwrap();
    bridge_mut.allow_remote = true;
    bridge_mut
        .allowed_origins
        .push("https://trusted.example".into());
    let mut evil_headers = authed_headers(&token, Some("https://attacker.example:3030"));
    evil_headers.insert(
        http::header::HOST,
        HeaderValue::from_static("attacker.example:3030"),
    );
    let cors_denied = send_http(
        &mut app,
        Method::OPTIONS,
        "/__vmux/ui/poll",
        evil_headers,
        Vec::new(),
    );
    assert_eq!(cors_denied.status(), StatusCode::FORBIDDEN);
}

#[test]
fn declarative_bind_spawns_page_and_auto_grants_ui_plugin_permissions() {
    let mut app = App::new();
    app.init_resource::<Total>()
        .add_plugins((
            TokioRuntimePlugin::default(),
            HttpServerPlugin,
            vmux_ecs::time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            UiPlugin::<BridgeTestState, BridgeBumpEvent>::default(),
            WebSessionPlugin,
        ))
        .add_observer(on_bump);
    app.world_mut().spawn((
        HttpServer::bind("127.0.0.1:0".parse().unwrap()),
        WebSessionConfig {
            title: String::from("Counter"),
            ..Default::default()
        },
    ));
    app.update();

    let token = {
        let mut q = app.world_mut().query::<&super::WebSession>();
        q.single(app.world())
            .expect("bridge spawned by plugin")
            .token
            .clone()
    };

    let post_body = serde_json::to_vec(&serde_json::json!({
        "id": BridgeBumpEvent::ID,
        "payload": { "delta": 5 }
    }))
    .unwrap();
    let resp = send_http(
        &mut app,
        Method::POST,
        "/__vmux/ui/event",
        authed_headers(&token, None),
        post_body,
    );
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(app.world().resource::<Total>().0, 5);

    let poll_resp = send_http(
        &mut app,
        Method::GET,
        "/__vmux/ui/poll?since=0",
        authed_headers(&token, None),
        Vec::new(),
    );
    assert_eq!(poll_resp.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(poll_resp.body()).unwrap();
    let frames = body["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["payload"]["value"], 5);
}
