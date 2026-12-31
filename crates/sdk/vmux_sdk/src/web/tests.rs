use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::{Entity, IntoScheduleConfigs, On, Query, ResMut, Resource, Single, With};
use dioxus::prelude::*;
use vmux_http::{
    AsyncRuntimePlugin, Call, HeaderName, HeaderValue, HttpServerPlugin, HttpServerSet, Method,
    Responder, Response, Server, ServerBound, StatusCode,
};

use super::{WebConfig, WebDocument, WebPlugin, WebRequest, WebServer, WebSet};

#[derive(Resource, Default)]
struct CounterState {
    count: i64,
    requests: u64,
}

#[component]
fn CounterPage(count: i64, requests: u64) -> Element {
    rsx! {
        main {
            h1 { "Counter App" }
            p { "Count: {count}" }
            p { "Requests: {requests}" }
        }
    }
}

fn send_raw_http(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn exchange_http(app: &mut App, addr: SocketAddr, request: &str) -> String {
    let payload = request.to_string();
    let handle = thread::spawn(move || send_raw_http(addr, &payload));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !handle.is_finished() {
        assert!(Instant::now() < deadline, "HTTP request timed out");
        app.update();
        thread::sleep(Duration::from_millis(5));
    }
    handle.join().unwrap()
}

fn bound_web_server(app: &mut App) -> (Entity, SocketAddr) {
    let world = app.world_mut();
    let (entity, bound) = world
        .query_filtered::<(Entity, &ServerBound), With<WebServer>>()
        .single(world)
        .expect("bound web server");
    (entity, bound.0)
}

fn handle_counter_routes(
    trigger: On<WebRequest>,
    mut state: ResMut<CounterState>,
    config: Single<&WebConfig>,
    mut responders: Query<&mut Responder>,
) {
    let request = trigger.event();
    let Ok(mut responder) = responders.get_mut(request.entity) else {
        return;
    };
    if responder.tx.is_none() {
        return;
    }
    let response = match (&request.method, request.path.as_str()) {
        (&Method::GET, "/") => {
            state.requests += 1;
            Response::from(WebDocument::from((
                *config,
                rsx! { CounterPage { count: state.count, requests: state.requests } },
            )))
        }
        (&Method::POST, "/inc") => {
            state.requests += 1;
            state.count += 1;
            Response::from(WebDocument::from((
                *config,
                rsx! { CounterPage { count: state.count, requests: state.requests } },
            )))
        }
        (&Method::GET, "/api/state") => {
            state.requests += 1;
            let body = format!(
                r#"{{"count":{},"requests":{}}}"#,
                state.count, state.requests
            );
            Response::from((StatusCode::OK, "application/json", body))
        }
        (&Method::POST, "/reset") => {
            state.count = 0;
            let mut response = Response::from(StatusCode::SEE_OTHER);
            response.headers.insert(
                HeaderName::from_static("location"),
                HeaderValue::from_static("/"),
            );
            response
        }
        _ => return,
    };
    if let Some(tx) = responder.tx.take() {
        let _ = tx.send(response);
    }
}

#[test]
fn serves_ssr_html_post_mutations_json_and_404_fallback() {
    let mut app = App::new();
    app.add_plugins((
        AsyncRuntimePlugin::default(),
        HttpServerPlugin,
        WebPlugin::bind("127.0.0.1:0".parse().unwrap())
            .title("Vmux & Web <App>")
            .stylesheet("body{background:#09090b}"),
    ))
    .init_resource::<CounterState>()
    .add_observer(handle_counter_routes);

    app.update();
    let (server, addr) = bound_web_server(&mut app);

    let home = exchange_http(
        &mut app,
        addr,
        "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(home.starts_with("HTTP/1.1 200 OK\r\n"), "{home}");
    assert!(
        home.contains("content-type: text/html; charset=utf-8\r\n"),
        "{home}"
    );
    assert!(
        home.contains("x-content-type-options: nosniff\r\n"),
        "{home}"
    );
    assert!(home.contains("x-frame-options: DENY\r\n"), "{home}");
    assert!(
        home.contains(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>Vmux &amp; Web &lt;App&gt;</title><style>body{background:#09090b}</style></head><body>"
        ),
        "{home}"
    );
    assert!(home.contains("<h1>Counter App</h1>"), "{home}");
    assert!(home.contains("Count: 0"), "{home}");
    assert!(home.contains("Requests: 1"), "{home}");

    let inc = exchange_http(
        &mut app,
        addr,
        "POST /inc HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    assert!(inc.starts_with("HTTP/1.1 200 OK\r\n"), "{inc}");
    assert!(inc.contains("Count: 1"), "{inc}");
    assert!(inc.contains("Requests: 2"), "{inc}");

    let json = exchange_http(
        &mut app,
        addr,
        "GET /api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(json.starts_with("HTTP/1.1 200 OK\r\n"), "{json}");
    assert!(
        json.contains("content-type: application/json\r\n"),
        "{json}"
    );
    assert!(
        json.ends_with("\r\n\r\n{\"count\":1,\"requests\":3}"),
        "{json}"
    );

    let redirect = exchange_http(
        &mut app,
        addr,
        "POST /reset HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    assert!(
        redirect.starts_with("HTTP/1.1 303 See Other\r\n"),
        "{redirect}"
    );
    assert!(redirect.contains("location: /\r\n"), "{redirect}");

    let missing = exchange_http(
        &mut app,
        addr,
        "GET /does-not-exist HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        missing.starts_with("HTTP/1.1 404 Not Found\r\n"),
        "{missing}"
    );

    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Call>>()
            .iter(app.world())
            .count(),
        0
    );
    app.world_mut().despawn(server);
}

#[derive(Resource, Default)]
struct ContestedReplies(usize);

fn handle_first_observer(
    trigger: On<WebRequest>,
    mut replies: ResMut<ContestedReplies>,
    mut responders: Query<&mut Responder>,
) {
    let request = trigger.event();
    let Ok(mut responder) = responders.get_mut(request.entity) else {
        return;
    };
    if request.method == Method::GET && request.path == "/first" {
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(Response::from((StatusCode::OK, "from-first")));
        }
    } else if request.method == Method::GET
        && request.path == "/contested"
        && let Some(tx) = responder.tx.take()
        && tx.send(Response::from((StatusCode::OK, "winner"))).is_ok()
    {
        replies.0 += 1;
    }
}

fn handle_second_observer(
    trigger: On<WebRequest>,
    mut replies: ResMut<ContestedReplies>,
    mut responders: Query<&mut Responder>,
) {
    let request = trigger.event();
    let Ok(mut responder) = responders.get_mut(request.entity) else {
        return;
    };
    if request.method == Method::GET && request.path == "/second" {
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(Response::from(WebDocument {
                title: String::from("Custom"),
                body: String::from("<p>second</p>"),
                status: StatusCode::ACCEPTED,
                ..WebDocument::default()
            }));
        }
    } else if request.method == Method::GET
        && request.path == "/contested"
        && let Some(tx) = responder.tx.take()
        && tx.send(Response::from((StatusCode::OK, "winner"))).is_ok()
    {
        replies.0 += 1;
    }
}

fn serve_custom_route(config: Single<&WebConfig>, mut requests: Query<(&Call, &mut Responder)>) {
    for (request, mut responder) in &mut requests {
        if request.uri.path() == "/first" {
            assert!(responder.tx.is_none());
        } else if request.uri.path() == "/system-route"
            && let Some(tx) = responder.tx.take()
        {
            let doc = WebDocument::from((*config, "<span>via-system</span>"));
            let _ = tx.send(Response::from(doc));
        }
    }
}

#[test]
fn multiple_observers_and_route_systems_compose_without_clobbering() {
    let mut app = App::new();
    app.add_plugins((
        AsyncRuntimePlugin::default(),
        HttpServerPlugin,
        WebPlugin::bind("127.0.0.1:0".parse().unwrap()).title("Plain Title"),
    ))
    .init_resource::<ContestedReplies>()
    .add_observer(handle_first_observer)
    .add_observer(handle_second_observer)
    .add_systems(Update, serve_custom_route.in_set(WebSet::Route));

    app.update();
    let (server, addr) = bound_web_server(&mut app);

    let first = exchange_http(
        &mut app,
        addr,
        "GET /first HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(first.starts_with("HTTP/1.1 200 OK\r\n"), "{first}");
    assert!(first.ends_with("\r\n\r\nfrom-first"), "{first}");

    let contested = exchange_http(
        &mut app,
        addr,
        "GET /contested HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(contested.starts_with("HTTP/1.1 200 OK\r\n"), "{contested}");
    assert!(contested.ends_with("\r\n\r\nwinner"), "{contested}");
    assert_eq!(app.world().resource::<ContestedReplies>().0, 1);

    let second = exchange_http(
        &mut app,
        addr,
        "GET /second HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(second.starts_with("HTTP/1.1 202 Accepted\r\n"), "{second}");
    assert!(
        second.contains(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>Custom</title></head><body><p>second</p></body></html>"
        ),
        "{second}"
    );

    let via_system = exchange_http(
        &mut app,
        addr,
        "GET /system-route HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        via_system.starts_with("HTTP/1.1 200 OK\r\n"),
        "{via_system}"
    );
    assert!(
        via_system.contains(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>Plain Title</title></head><body><span>via-system</span></body></html>"
        ),
        "{via_system}"
    );
    assert!(!via_system.contains("<style>"), "{via_system}");

    app.world_mut().despawn(server);
}

fn handle_manual_http_server(mut requests: Query<(&Call, &mut Responder)>) {
    for (request, mut responder) in &mut requests {
        if request.uri.path() == "/manual"
            && let Some(tx) = responder.tx.take()
        {
            let _ = tx.send(Response::from((StatusCode::OK, "manual-ok")));
        }
    }
}

#[test]
fn non_web_http_servers_are_not_intercepted_by_web_fallback() {
    let mut app = App::new();
    app.add_plugins((
        AsyncRuntimePlugin::default(),
        HttpServerPlugin,
        WebPlugin::bind("127.0.0.1:0".parse().unwrap()),
    ))
    .add_systems(
        Update,
        handle_manual_http_server
            .in_set(HttpServerSet::Serve)
            .after(WebSet::Fallback),
    );

    let manual_server = app
        .world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
        .id();
    app.update();

    let (web_server, web_addr) = bound_web_server(&mut app);
    let manual_addr = app
        .world()
        .get::<ServerBound>(manual_server)
        .expect("bound manual server")
        .0;

    let manual_reply = exchange_http(
        &mut app,
        manual_addr,
        "GET /manual HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        manual_reply.starts_with("HTTP/1.1 200 OK\r\n"),
        "{manual_reply}"
    );
    assert!(
        manual_reply.ends_with("\r\n\r\nmanual-ok"),
        "{manual_reply}"
    );

    let web_reply = exchange_http(
        &mut app,
        web_addr,
        "GET /manual HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        web_reply.starts_with("HTTP/1.1 404 Not Found\r\n"),
        "{web_reply}"
    );

    app.world_mut().despawn(manual_server);
    app.world_mut().despawn(web_server);
}
