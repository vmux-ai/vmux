use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use vmux_app::ecs::channel::{AsyncChannelPlugin, MessageSender};
use vmux_app::http::{
    HttpRequest, HttpResponder, HttpResponse, HttpServer, HttpServerBound, HttpServerSet, Method,
    StatusCode,
};
use vmux_app::prelude::*;

#[derive(Resource, Default)]
struct WebCounter {
    count: i64,
    requests: u64,
}

#[derive(Serialize)]
struct CounterJson {
    count: i64,
    requests: u64,
}

#[derive(Resource, Clone, Copy)]
struct HeadlessSmokeMode(bool);

#[derive(Message, Clone)]
struct SmokeFinished(SocketAddr);

#[component]
fn WebAppPage(count: i64, requests: u64) -> Element {
    rsx! {
        main {
            h1 { "Vmux Framework Web App" }
            p { "Canonical ECS count: {count}" }
            p { "Total HTTP requests served: {requests}" }
            form { method: "post", action: "/inc", button { r#type: "submit", "+1" } }
            form { method: "post", action: "/dec", button { r#type: "submit", "-1" } }
        }
    }
}

struct WebAppPlugin {
    bind_addr: SocketAddr,
    headless: bool,
}

impl Plugin for WebAppPlugin {
    fn build(&self, app: &mut App) {
        let bind_addr = self.bind_addr;
        app.insert_resource(HeadlessSmokeMode(self.headless))
            .init_resource::<WebCounter>()
            .add_plugins(AsyncChannelPlugin::message::<SmokeFinished>())
            .add_systems(Startup, move |mut commands: Commands| {
                commands.spawn(HttpServer::bind(bind_addr));
            })
            .add_systems(
                Update,
                (on_server_bound, handle_http_requests, finish_smoke)
                    .chain()
                    .in_set(HttpServerSet::Serve),
            );
    }
}

fn on_server_bound(
    servers: Query<(Entity, &HttpServerBound), Added<HttpServerBound>>,
    headless: Res<HeadlessSmokeMode>,
    runtime: Res<TokioRuntime>,
    sender: Res<MessageSender<SmokeFinished>>,
    mut commands: Commands,
) {
    for (entity, bound) in &servers {
        let addr = bound.addr();
        if !headless.0 {
            println!("Vmux Web Client listening on http://{addr}");
            continue;
        }
        let sender = sender.clone();
        let task = runtime.spawn(async move {
            let home = send_raw_http(
                addr,
                "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await;
            assert!(home.contains("200 OK"));
            assert!(home.contains("Vmux Framework Web App"));

            let inc = send_raw_http(
                addr,
                "POST /inc HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
            assert!(inc.contains("Canonical ECS count: 1"));

            let state = send_raw_http(
                addr,
                "GET /api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await;
            assert!(state.contains("\"count\":1"));

            let _ = sender.send(SmokeFinished(addr));
        });
        commands.entity(entity).insert(task);
    }
}

fn finish_smoke(
    mut finished: MessageReader<SmokeFinished>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for event in finished.read() {
        println!("web client smoke passed on http://{}", event.0);
        shutdown.write(ShutdownRequest::new(AppExit::Success));
    }
}

fn handle_http_requests(
    mut counter: ResMut<WebCounter>,
    mut requests: Query<(&HttpRequest, &mut HttpResponder)>,
) {
    for (request, mut responder) in &mut requests {
        if responder.is_responded() {
            continue;
        }
        counter.requests += 1;
        let response = match (request.method(), request.path()) {
            (&Method::GET, "/") => render_html(&counter),
            (&Method::POST, "/inc") => {
                counter.count += 1;
                render_html(&counter)
            }
            (&Method::POST, "/dec") => {
                counter.count -= 1;
                render_html(&counter)
            }
            (&Method::GET, "/api/state") => HttpResponse::json(
                StatusCode::OK,
                &CounterJson {
                    count: counter.count,
                    requests: counter.requests,
                },
            )
            .unwrap_or_else(|error| HttpResponse::internal_error(error.to_string())),
            _ => HttpResponse::not_found(),
        };
        responder.respond(response);
    }
}

fn render_html(counter: &WebCounter) -> HttpResponse {
    let body = dioxus_ssr::render_element(rsx! {
        WebAppPage { count: counter.count, requests: counter.requests }
    });
    HttpResponse::ok(format!(
        "<!doctype html><html><head><title>Vmux Web Client</title></head><body>{body}</body></html>"
    ))
    .with_header("content-type", "text/html; charset=utf-8")
}

async fn send_raw_http(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    String::from_utf8(bytes).unwrap()
}

fn main() {
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let bind_addr: SocketAddr = if headless {
        "127.0.0.1:0".parse().unwrap()
    } else {
        std::env::var("VMUX_WEB_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:3030".to_string())
            .parse()
            .unwrap()
    };
    let runner = if headless {
        HeadlessRunnerPlugin::headless()
    } else {
        HeadlessRunnerPlugin::default()
    };

    App::new()
        .add_plugins((
            ServerPlugins.set(runner),
            WebAppPlugin {
                bind_addr,
                headless,
            },
        ))
        .run();
}
