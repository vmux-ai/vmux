use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use vmux_app::ecs::channel::{AsyncChannelPlugin, MessageSender};
use vmux_app::ecs::{Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownSet};
use vmux_app::http::{
    HttpRequest, HttpResponder, HttpResponse, HttpServer, HttpServerBound, HttpServerSet, Method,
    StatusCode,
};
use vmux_app::prelude::*;

fn main() {
    // Run a headless HTTP daemon with graceful shutdown barriers.
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let bind_addr: SocketAddr = if headless {
        "127.0.0.1:0".parse().unwrap()
    } else {
        std::env::var("VMUX_SERVICE_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:4040".to_string())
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
            DaemonServicePlugin {
                bind_addr,
                headless,
            },
        ))
        .run();
}

// Composes HTTP health checks with staged shutdown drain barriers.
struct DaemonServicePlugin {
    bind_addr: SocketAddr,
    headless: bool,
}

impl Plugin for DaemonServicePlugin {
    fn build(&self, app: &mut App) {
        let bind_addr = self.bind_addr;
        app.insert_resource(HeadlessSmokeMode(self.headless))
            .init_resource::<ServiceMetrics>()
            .add_plugins(AsyncChannelPlugin::message::<SmokeFinished>())
            .add_systems(Startup, move |mut commands: Commands| {
                commands.spawn(HttpServer::bind(bind_addr));
            })
            .add_systems(
                Update,
                (on_server_bound, serve_health, finish_smoke)
                    .chain()
                    .in_set(HttpServerSet::Serve),
            )
            .add_systems(Shutdown, begin_drain.in_set(ShutdownSet::Drain))
            .add_systems(Update, finish_drain)
            .add_systems(
                ShutdownComplete,
                verify_drained.in_set(ShutdownSet::Complete),
            );
    }
}

// Announces the bound endpoint or runs a `/healthz` smoke test in headless mode.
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
            println!("Vmux Service Daemon listening on http://{addr}/healthz");
            continue;
        }
        let sender = sender.clone();
        let task = runtime.spawn(async move {
            let body = http_get(addr, "/healthz").await;
            assert!(body.contains("200 OK"));
            assert!(body.contains("\"status\":\"ok\""));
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
        println!("service daemon smoke passed on http://{}/healthz", event.0);
        shutdown.write(ShutdownRequest::new(AppExit::Success));
    }
}

fn serve_health(
    mut metrics: ResMut<ServiceMetrics>,
    mut requests: Query<(&HttpRequest, &mut HttpResponder)>,
) {
    for (request, mut responder) in &mut requests {
        if responder.is_responded() {
            continue;
        }
        let response = match (request.method(), request.path()) {
            (&Method::GET, "/healthz") => {
                metrics.health_checks += 1;
                HttpResponse::json(
                    StatusCode::OK,
                    &HealthPayload {
                        status: "ok",
                        health_checks: metrics.health_checks,
                    },
                )
                .unwrap_or_else(|error| HttpResponse::internal_error(error.to_string()))
            }
            _ => HttpResponse::not_found(),
        };
        responder.respond(response);
    }
}

// Spawns a ShutdownBarrier so shutdown waits until metrics flush completes.
fn begin_drain(mut commands: Commands) {
    commands.spawn((DrainBarrier, ShutdownBarrier, Name::new("flush-metrics")));
}

fn finish_drain(
    barriers: Query<Entity, With<DrainBarrier>>,
    mut metrics: ResMut<ServiceMetrics>,
    mut commands: Commands,
) {
    for entity in &barriers {
        metrics.drained = true;
        commands.entity(entity).despawn();
    }
}

fn verify_drained(metrics: Res<ServiceMetrics>, headless: Res<HeadlessSmokeMode>) {
    if headless.0 {
        assert!(metrics.drained);
    }
}

async fn http_get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let raw = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(raw.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    String::from_utf8(bytes).unwrap()
}

#[derive(Resource, Default)]
struct ServiceMetrics {
    health_checks: u64,
    drained: bool,
}

#[derive(Component)]
struct DrainBarrier;

#[derive(Serialize)]
struct HealthPayload {
    status: &'static str,
    health_checks: u64,
}

#[derive(Resource, Clone, Copy)]
struct HeadlessSmokeMode(bool);

#[derive(Message, Clone)]
struct SmokeFinished(SocketAddr);
