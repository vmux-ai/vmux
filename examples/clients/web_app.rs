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

fn main() {
    // Bind an ephemeral port and run a self-test when headless; serve on :3030 otherwise.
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

// Binds the HTTP server and serves server-rendered Dioxus pages from ECS state.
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

#[component]
fn WebAppPage(count: i64, requests: u64) -> Element {
    rsx! {
        main { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans flex items-center justify-center p-6",
            div { class: "w-full max-w-md rounded-xl border border-zinc-800 bg-zinc-900 p-6 space-y-4",
                h1 { class: "text-xl font-semibold tracking-tight", "Vmux Framework Web App" }
                div { class: "space-y-1 text-sm text-zinc-300",
                    p { "Canonical ECS count: {count}" }
                    p { class: "text-zinc-400", "Total HTTP requests served: {requests}" }
                }
                div { class: "flex gap-2 pt-2",
                    form { method: "post", action: "/inc",
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                            r#type: "submit",
                            "+1"
                        }
                    }
                    form { method: "post", action: "/dec",
                        button {
                            class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-4 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                            r#type: "submit",
                            "-1"
                        }
                    }
                }
            }
        }
    }
}

// Logs the listening address or drives an automated HTTP smoke check in headless mode.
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

// Routes HTML and JSON requests directly against the canonical ECS resource.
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

// Embeds the compiled Tailwind stylesheet in the SSR HTML document.
fn render_html(counter: &WebCounter) -> HttpResponse {
    let body = dioxus_ssr::render_element(rsx! {
        WebAppPage { count: counter.count, requests: counter.requests }
    });
    let css = vmux_examples::STYLESHEET;
    HttpResponse::html(
        StatusCode::OK,
        format!(
            "<!doctype html><html><head><title>Vmux Web Client</title><style>{css}</style></head><body>{body}</body></html>"
        ),
    )
}

async fn send_raw_http(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    String::from_utf8(bytes).unwrap()
}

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
