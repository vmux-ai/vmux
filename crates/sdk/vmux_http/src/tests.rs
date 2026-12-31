use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream as TokioTcpStream;
use tokio::runtime::{Builder, Runtime as AsyncRuntime};
use tokio::sync::oneshot;
use tokio::time;
use vmux_ecs::HeadlessTokioRunner;
use vmux_ecs::ShutdownRequest;

use super::*;

fn test_runtime() -> AsyncRuntime {
    Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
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

async fn send_raw_http_async(addr: SocketAddr, request: &str) -> String {
    let mut stream = TokioTcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    String::from_utf8(response).unwrap()
}

fn wait_port_closed(addr: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_err() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "port {addr} stayed open after server despawn"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
struct EchoPayload {
    message: String,
}

fn handle_echo_requests(mut requests: Query<(&Call, &mut Responder)>) {
    for (request, mut responder) in &mut requests {
        if request.method == Method::GET && request.uri.path() == "/hello" {
            let query = request.uri.query().unwrap_or("");
            let mut response = Response::from((StatusCode::OK, format!("hello:{query}")));
            response.headers.insert(
                HeaderName::from_static("x-vmux-test"),
                HeaderValue::from_static("ok"),
            );
            assert!(
                responder
                    .tx
                    .take()
                    .is_some_and(|tx| tx.send(response).is_ok())
            );
        } else if request.method == Method::POST && request.uri.path() == "/echo" {
            let payload: EchoPayload = serde_json::from_slice(&request.body).unwrap();
            let bytes = serde_json::to_vec(&payload).unwrap();
            let response = Response::from((StatusCode::CREATED, "application/json", bytes));
            assert!(
                responder
                    .tx
                    .take()
                    .is_some_and(|tx| tx.send(response).is_ok())
            );
        } else {
            assert!(responder.tx.take().is_some_and(|tx| {
                tx.send(Response::from((StatusCode::NOT_FOUND, "not found")))
                    .is_ok()
            }));
        }
    }
}

#[test]
fn get_and_post_requests_roundtrip_through_ecs_systems() {
    let runtime = test_runtime();
    let mut app = App::new();
    app.add_plugins((HttpServerPlugin, HttpServerPlugin))
        .insert_resource(Runtime(runtime.handle().clone()))
        .add_systems(Update, handle_echo_requests.in_set(HttpServerSet::Serve));

    let server = app
        .world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
        .id();
    app.update();
    let addr = app
        .world()
        .get::<ServerBound>(server)
        .expect("server bound")
        .0;

    let get_handle = thread::spawn(move || {
        send_raw_http(
            addr,
            "GET /hello?name=vmux HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !get_handle.is_finished() {
        assert!(Instant::now() < deadline, "timed out waiting for GET");
        app.update();
        thread::sleep(Duration::from_millis(5));
    }
    let get_response = get_handle.join().unwrap();
    assert!(
        get_response.starts_with("HTTP/1.1 200 OK\r\n"),
        "{get_response}"
    );
    assert!(
        get_response.contains("x-vmux-test: ok\r\n"),
        "{get_response}"
    );
    assert!(
        get_response.ends_with("\r\n\r\nhello:name=vmux"),
        "{get_response}"
    );

    let body = r#"{"message":"ping"}"#;
    let post_request = format!(
        "POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let post_handle = thread::spawn(move || send_raw_http(addr, &post_request));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !post_handle.is_finished() {
        assert!(Instant::now() < deadline, "timed out waiting for POST");
        app.update();
        thread::sleep(Duration::from_millis(5));
    }
    let post_response = post_handle.join().unwrap();
    assert!(
        post_response.starts_with("HTTP/1.1 201 Created\r\n"),
        "{post_response}"
    );
    assert!(
        post_response.contains("content-type: application/json\r\n"),
        "{post_response}"
    );
    assert!(post_response.ends_with(body), "{post_response}");

    app.update();
    let remaining = app
        .world_mut()
        .query_filtered::<Entity, With<Call>>()
        .iter(app.world())
        .count();
    assert_eq!(remaining, 0);

    app.world_mut().despawn(server);
    wait_port_closed(addr);
}

fn despawn_unhandled_requests(requests: Query<Entity, With<Call>>, mut commands: Commands) {
    for entity in &requests {
        commands.entity(entity).despawn();
    }
}

#[test]
fn despawning_unhandled_request_sends_500_instead_of_hanging() {
    let runtime = test_runtime();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let mut app = App::new();
    app.add_plugins(HttpServerPlugin).add_systems(
        Update,
        despawn_unhandled_requests.in_set(HttpServerSet::Serve),
    );

    let server = app
        .world_mut()
        .spawn(Server {
            runtime: Some(runtime.handle().clone()),
            ..Server::from(listener)
        })
        .id();
    app.update();
    assert_eq!(app.world().get::<ServerBound>(server).unwrap().0, addr);

    let client = thread::spawn(move || {
        send_raw_http(
            addr,
            "GET /drop HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() {
        assert!(Instant::now() < deadline, "client hung on dropped request");
        app.update();
        thread::sleep(Duration::from_millis(5));
    }
    let response = client.join().unwrap();
    assert!(
        response.starts_with("HTTP/1.1 500 Internal Server Error\r\n"),
        "{response}"
    );

    app.world_mut().despawn(server);
    wait_port_closed(addr);
}

#[derive(Resource)]
struct DelayedReply {
    addr_tx: Option<oneshot::Sender<SocketAddr>>,
    release_rx: Option<oneshot::Receiver<()>>,
    shutdown_sent: bool,
}

fn publish_bound_addr(
    bound: Query<&ServerBound, Added<ServerBound>>,
    mut state: ResMut<DelayedReply>,
) {
    for bound in &bound {
        if let Some(tx) = state.addr_tx.take() {
            let _ = tx.send(bound.0);
        }
    }
}

fn hold_then_reply_during_shutdown(
    mut requests: Query<(&Call, &mut Responder)>,
    mut state: ResMut<DelayedReply>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for (request, mut responder) in &mut requests {
        if request.uri.path() == "/slow" && !state.shutdown_sent {
            state.shutdown_sent = true;
            shutdown.write(ShutdownRequest::default());
        }
        if let Some(rx) = state.release_rx.as_mut()
            && rx.try_recv().is_ok()
        {
            state.release_rx = None;
            if let Some(tx) = responder.tx.take() {
                let _ = tx.send(Response::from((StatusCode::OK, "drained-ok")));
            }
        }
    }
}

#[test]
fn graceful_shutdown_drains_in_flight_request_and_closes_port() {
    let runtime = test_runtime();
    let (addr_tx, addr_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(runtime.handle().clone());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((ShutdownPlugin, HttpServerPlugin))
        .insert_resource(Runtime(runtime.handle().clone()))
        .insert_resource(DelayedReply {
            addr_tx: Some(addr_tx),
            release_rx: Some(release_rx),
            shutdown_sent: false,
        })
        .add_systems(
            Update,
            (publish_bound_addr, hold_then_reply_during_shutdown).in_set(HttpServerSet::Serve),
        );
    app.world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()));

    let client_handle = runtime.spawn(async move {
        let addr = addr_rx.await.unwrap();
        let release_handle = handle.clone();
        tokio::spawn(async move {
            time::sleep(Duration::from_millis(30)).await;
            let _ = release_tx.send(());
            let _ = release_handle.wake_tx.send(());
        });
        let response = send_raw_http_async(
            addr,
            "GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        (addr, response)
    });

    let started = Instant::now();
    let exit = runner.run(&mut app);
    assert_eq!(exit, bevy_app::AppExit::Success);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "shutdown should complete immediately after in-flight request drains"
    );
    let (addr, response) = runtime.block_on(client_handle).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.ends_with("\r\n\r\ndrained-ok"), "{response}");
    wait_port_closed(addr);
}

#[test]
fn missing_runtime_records_server_error() {
    let mut app = App::new();
    app.add_plugins(HttpServerPlugin);
    let server = app
        .world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
        .id();
    app.update();
    assert!(app.world().get::<ServerBound>(server).is_none());
    let error = app.world().get::<HttpServerError>(server).unwrap();
    assert!(error.0.contains("tokio runtime"));
}

#[test]
fn oversized_request_body_returns_413_without_spawning_entity() {
    let runtime = test_runtime();
    let mut app = App::new();
    app.add_plugins(HttpServerPlugin)
        .insert_resource(Runtime(runtime.handle().clone()));

    let server = app
        .world_mut()
        .spawn(Server {
            max_body_bytes: 4,
            ..Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap())
        })
        .id();
    app.update();
    let addr = app
        .world()
        .get::<ServerBound>(server)
        .expect("server bound")
        .0;

    let response = send_raw_http(
        addr,
        "POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\nConnection: close\r\n\r\n12345678",
    );
    assert!(
        response.starts_with("HTTP/1.1 413 Payload Too Large\r\n"),
        "{response}"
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
    wait_port_closed(addr);
}

#[derive(Resource)]
struct HoldGate {
    arrived_tx: Option<oneshot::Sender<()>>,
    release_rx: Option<oneshot::Receiver<()>>,
}

fn handle_gated_requests(mut requests: Query<(&Call, &mut Responder)>, mut gate: ResMut<HoldGate>) {
    for (request, mut responder) in &mut requests {
        if request.uri.path() == "/hold" {
            if let Some(tx) = gate.arrived_tx.take() {
                let _ = tx.send(());
            }
            if let Some(rx) = gate.release_rx.as_mut()
                && rx.try_recv().is_ok()
            {
                gate.release_rx = None;
                if let Some(tx) = responder.tx.take() {
                    let _ = tx.send(Response::from((StatusCode::OK, "released")));
                }
            }
        } else if let Some(tx) = responder.tx.take() {
            let _ = tx.send(Response::from((StatusCode::OK, "pong")));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn max_connections_rejects_excess_and_recovers_after_close() {
    let (arrived_tx, arrived_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let (addr_tx, addr_rx) = oneshot::channel();
    let mut app = App::new();
    app.add_plugins((ShutdownPlugin, HttpServerPlugin))
        .insert_resource(Runtime(Handle::current()))
        .insert_resource(DelayedReply {
            addr_tx: Some(addr_tx),
            release_rx: None,
            shutdown_sent: false,
        })
        .insert_resource(HoldGate {
            arrived_tx: Some(arrived_tx),
            release_rx: Some(release_rx),
        })
        .add_systems(
            Update,
            (publish_bound_addr, handle_gated_requests).in_set(HttpServerSet::Serve),
        );
    app.world_mut().spawn(Server {
        max_connections: Some(1),
        ..Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap())
    });

    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let first = tokio::spawn(async move {
            send_raw_http_async(
                addr,
                "GET /hold HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await
        });
        arrived_rx.await.unwrap();

        let mut second = TokioTcpStream::connect(addr).await.unwrap();
        let _ = second
            .write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await;
        let mut rejected = Vec::new();
        let read_result = second.read_to_end(&mut rejected).await;
        assert!(
            read_result.is_err() || rejected.is_empty(),
            "excess connection must be rejected immediately, got: {:?}",
            String::from_utf8_lossy(&rejected)
        );
        drop(second);

        let _ = release_tx.send(());
        let _ = driver_handle.wake_tx.send(());
        let first_response = first.await.unwrap();
        assert!(
            first_response.starts_with("HTTP/1.1 200 OK\r\n"),
            "{first_response}"
        );
        assert!(
            first_response.ends_with("\r\n\r\nreleased"),
            "{first_response}"
        );

        let deadline = Instant::now() + Duration::from_secs(2);
        let recovered = loop {
            let mut third = TokioTcpStream::connect(addr).await.unwrap();
            let _ = third
                .write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await;
            let mut bytes = Vec::new();
            if third.read_to_end(&mut bytes).await.is_ok() && !bytes.is_empty() {
                break String::from_utf8(bytes).unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "connection slot never recovered after first connection closed"
            );
            time::sleep(Duration::from_millis(10)).await;
        };
        assert!(recovered.starts_with("HTTP/1.1 200 OK\r\n"), "{recovered}");
        assert!(recovered.ends_with("\r\n\r\npong"), "{recovered}");

        let _ = driver_handle.shutdown_tx.try_send(());
        addr
    });

    let exit = runner.run_async(&mut app).await;
    assert_eq!(exit, bevy_app::AppExit::Success);
    let addr = client_task.await.unwrap();
    wait_port_closed(addr);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn request_timeout_returns_504_on_stalled_handler_and_408_on_stalled_body() {
    let server_spec = Server {
        request_timeout: Some(Duration::from_millis(80)),
        header_read_timeout: Some(Duration::from_millis(80)),
        ..Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap())
    };
    assert_eq!(server_spec.request_timeout, Some(Duration::from_millis(80)));
    assert_eq!(
        server_spec.header_read_timeout,
        Some(Duration::from_millis(80))
    );

    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((ShutdownPlugin, HttpServerPlugin))
        .insert_resource(Runtime(Handle::current()))
        .insert_resource(DelayedReply {
            addr_tx: Some(addr_tx),
            release_rx: None,
            shutdown_sent: false,
        })
        .add_systems(Update, publish_bound_addr.in_set(HttpServerSet::Serve));
    app.world_mut().spawn(server_spec);

    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();

        let gateway_timeout = send_raw_http_async(
            addr,
            "GET /stall HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            gateway_timeout.starts_with("HTTP/1.1 504 Gateway Timeout\r\n"),
            "{gateway_timeout}"
        );

        let mut body_stream = TokioTcpStream::connect(addr).await.unwrap();
        body_stream
            .write_all(
                b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial",
            )
            .await
            .unwrap();
        body_stream.flush().await.unwrap();
        let mut body_response = Vec::new();
        body_stream.read_to_end(&mut body_response).await.unwrap();
        let body_response = String::from_utf8(body_response).unwrap();
        assert!(
            body_response.starts_with("HTTP/1.1 408 Request Timeout\r\n"),
            "{body_response}"
        );

        let mut header_stream = TokioTcpStream::connect(addr).await.unwrap();
        header_stream
            .write_all(b"GET /slow-header HTTP/1.1\r\nHost: local")
            .await
            .unwrap();
        header_stream.flush().await.unwrap();
        let header_started = Instant::now();
        let mut header_buf = Vec::new();
        let _ = header_stream.read_to_end(&mut header_buf).await;
        assert!(
            header_started.elapsed() < Duration::from_secs(2),
            "stalled header connection should close promptly on header_read_timeout"
        );

        let _ = driver_handle.shutdown_tx.try_send(());
        addr
    });

    let started = Instant::now();
    let exit = runner.run_async(&mut app).await;
    assert_eq!(exit, bevy_app::AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    let addr = client_task.await.unwrap();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Call>>()
            .iter(app.world())
            .count(),
        0
    );
    wait_port_closed(addr);
}

fn serve_async_roundtrip(
    mut requests: Query<(&Call, &mut Responder)>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for (request, mut responder) in &mut requests {
        if request.uri.path() == "/ping" {
            if let Some(tx) = responder.tx.take() {
                let _ = tx.send(Response::from((StatusCode::OK, "async-pong")));
            }
            shutdown.write(ShutdownRequest::default());
        } else if let Some(tx) = responder.tx.take() {
            let _ = tx.send(Response::from((StatusCode::NOT_FOUND, "not found")));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_async_drives_http_server_inside_tokio_test() {
    let (addr_tx, addr_rx) = oneshot::channel();
    let mut runner = HeadlessTokioRunner::new(Handle::current())
        .with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((ShutdownPlugin, HttpServerPlugin))
        .insert_resource(Runtime(Handle::current()))
        .insert_resource(DelayedReply {
            addr_tx: Some(addr_tx),
            release_rx: None,
            shutdown_sent: false,
        })
        .add_systems(
            Update,
            (publish_bound_addr, serve_async_roundtrip).in_set(HttpServerSet::Serve),
        );
    app.world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()));

    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let response = send_raw_http_async(
            addr,
            "GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        (addr, response)
    });

    let started = Instant::now();
    let exit = runner.run_async(&mut app).await;
    assert_eq!(exit, bevy_app::AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    let (addr, response) = client_task.await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.ends_with("\r\n\r\nasync-pong"), "{response}");
    wait_port_closed(addr);
}

#[test]
fn http_server_binds_without_manual_http_runtime() {
    let mut app = App::new();
    app.add_plugins((AsyncRuntimePlugin::default(), HttpServerPlugin));
    let server = app
        .world_mut()
        .spawn(Server::from("127.0.0.1:0".parse::<SocketAddr>().unwrap()))
        .id();
    app.update();
    assert!(app.world().get::<ServerBound>(server).is_some());
}
