use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::{ShutdownPlugin, ShutdownRequest};
use vmux_app::http::{
    Call, HeaderName, HeaderValue, HttpServerPlugin, HttpServerSet, Method, Responder, Response,
    Runtime, Server, ServerBound, StatusCode,
};
use vmux_app::job::JobsPlugin;
use vmux_app::runner::{AppRunner, HeadlessTokioRunner};

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
struct HealthBody {
    status: String,
}

#[derive(Resource)]
struct BoundChannel(Option<oneshot::Sender<SocketAddr>>);

fn notify_bound(bound: Query<&ServerBound, Added<ServerBound>>, mut channel: ResMut<BoundChannel>) {
    for bound in &bound {
        if let Some(tx) = channel.0.take() {
            let _ = tx.send(bound.0);
        }
    }
}

fn serve_routes(
    mut requests: Query<(&Call, &mut Responder)>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for (request, mut responder) in &mut requests {
        let Some(tx) = responder.tx.take() else {
            continue;
        };
        match (&request.method, request.uri.path()) {
            (&Method::GET, "/health") => {
                let bytes = serde_json::to_vec(&HealthBody {
                    status: "ok".into(),
                })
                .unwrap();
                let response = Response::from((StatusCode::OK, "application/json", bytes));
                let _ = tx.send(response);
            }
            (&Method::POST, "/stop") => {
                let body = std::str::from_utf8(&request.body).unwrap_or("").to_string();
                let mut response = Response::from((StatusCode::OK, format!("bye:{body}")));
                response.headers.insert(
                    HeaderName::from_static("x-consumer"),
                    HeaderValue::from_static("vmux"),
                );
                let _ = tx.send(response);
                shutdown.write(ShutdownRequest::default());
            }
            _ => {
                let _ = tx.send(Response::from((StatusCode::NOT_FOUND, "not found")));
            }
        }
    }
}

async fn send_http(addr: SocketAddr, raw: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(raw.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn http_server_plugin_composes_with_headless_runner_and_shutdown() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (addr_tx, addr_rx) = oneshot::channel();

    let mut app = App::new();
    app.add_plugins((VmuxEcsPlugin, JobsPlugin, ShutdownPlugin, HttpServerPlugin))
        .insert_resource(Runtime(runtime.handle().clone()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .add_systems(
            Update,
            (notify_bound, serve_routes).in_set(HttpServerSet::Serve),
        )
        .set_runner(AppRunner::from(
            HeadlessTokioRunner::new(runtime.handle().clone())
                .with_housekeeping_floor(Duration::from_secs(30)),
        ));
    app.world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()));

    let client = runtime.spawn(async move {
        let addr = addr_rx.await.unwrap();
        let health = send_http(
            addr,
            "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        let stop = send_http(
            addr,
            "POST /stop HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndone",
        )
        .await;
        (addr, health, stop)
    });

    let started = Instant::now();
    assert_eq!(app.run(), AppExit::Success);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "http server should wake headless runner immediately without waiting on housekeeping floor"
    );
    let (addr, health, stop) = runtime.block_on(client).unwrap();
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n"), "{health}");
    assert!(health.ends_with(r#"{"status":"ok"}"#), "{health}");
    assert!(stop.starts_with("HTTP/1.1 200 OK\r\n"), "{stop}");
    assert!(stop.contains("x-consumer: vmux\r\n"), "{stop}");
    assert!(stop.ends_with("\r\n\r\nbye:done"), "{stop}");

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_err() {
            break;
        }
        assert!(Instant::now() < deadline, "server port stayed open");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn run_async_and_hardened_http_server_work_inside_tokio_runtime() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        let handle = tokio::runtime::Handle::current();
        let (addr_tx, addr_rx) = oneshot::channel();
        let mut runner = HeadlessTokioRunner::new(handle.clone())
            .with_housekeeping_floor(Duration::from_secs(30));

        let mut app = App::new();
        app.add_plugins((
            VmuxEcsPlugin,
        JobsPlugin,
            ShutdownPlugin,
            HttpServerPlugin,
        ))
        .insert_resource(Runtime(handle))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .add_systems(
            Update,
            (notify_bound, serve_routes).in_set(HttpServerSet::Serve),
        );
        app.world_mut().spawn(Server {
            max_connections: Some(4),
            request_timeout: Some(Duration::from_millis(150)),
            header_read_timeout: Some(Duration::from_millis(150)),
            ..Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap())
        });

        let client = tokio::spawn(async move {
            let addr = addr_rx.await.unwrap();
            let health = send_http(
                addr,
                "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await;

            let mut stalled_body = TcpStream::connect(addr).await.unwrap();
            stalled_body
                .write_all(
                    b"POST /stop HTTP/1.1\r\nHost: localhost\r\nContent-Length: 64\r\nConnection: close\r\n\r\nhi",
                )
                .await
                .unwrap();
            stalled_body.flush().await.unwrap();
            let mut timeout_bytes = Vec::new();
            stalled_body.read_to_end(&mut timeout_bytes).await.unwrap();
            let timeout_response = String::from_utf8(timeout_bytes).unwrap();

            let stop = send_http(
                addr,
                "POST /stop HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
            )
            .await;
            (addr, health, timeout_response, stop)
        });

        let started = Instant::now();
        assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
        assert!(started.elapsed() < Duration::from_secs(5));
        let (addr, health, timeout_response, stop) = client.await.unwrap();
        assert!(health.starts_with("HTTP/1.1 200 OK\r\n"), "{health}");
        assert!(
            timeout_response.starts_with("HTTP/1.1 408 Request Timeout\r\n"),
            "{timeout_response}"
        );
        assert!(stop.starts_with("HTTP/1.1 200 OK\r\n"), "{stop}");
        assert!(stop.ends_with("\r\n\r\nbye:ok"), "{stop}");

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_err() {
                break;
            }
            assert!(Instant::now() < deadline, "server port stayed open");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
}
