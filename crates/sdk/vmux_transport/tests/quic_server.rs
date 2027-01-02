#![cfg(feature = "quic-server")]

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, Update};
use bevy_ecs::prelude::*;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use vmux_ecs::AsyncTaskHandle;
use vmux_ecs::{HeadlessTokioRunner, RunnerHandle};
use vmux_ecs::{ShutdownPlugin, ShutdownRequest, ShutdownTimeout};
use vmux_time::{Clock, ClockAdvanced, TimePlugin};
use vmux_transport::framing::{FrameStreamAccept, FrameStreamOpen};
use vmux_transport::quic::server::{
    Bytes, Endpoint, Frame, FrameStream, LengthPrefixed, LengthPrefixedRead, LengthPrefixedWrite,
    QuicClientEndpoint, QuicFrameReceived, QuicPeer, QuicPeerConnected, QuicPeerDisconnected,
    QuicRuntime, QuicSendFrame, QuicSendRejected, QuicServer, QuicServerBound, QuicServerConfig,
    QuicServerError, QuicServerPlugin, QuicServerSet, RateLimitPolicy, SelfSignedIdentity, Trust,
};
use vmux_transport::quic::{ALPN, MessageType};

fn test_identity() -> SelfSignedIdentity {
    SelfSignedIdentity::try_from(vec!["localhost".into(), "127.0.0.1".into()]).unwrap()
}

fn test_client(identity: &SelfSignedIdentity, addr: SocketAddr) -> Endpoint {
    QuicClientEndpoint::try_from((
        &Trust::Desktop {
            fingerprint: identity.fingerprint.clone(),
        },
        addr,
    ))
    .unwrap()
    .0
}

#[derive(Resource)]
struct BoundChannel(Option<oneshot::Sender<SocketAddr>>);

fn publish_bound(
    bound: Query<&QuicServerBound, Added<QuicServerBound>>,
    mut channel: ResMut<BoundChannel>,
) {
    for bound in &bound {
        if let Some(tx) = channel.0.take() {
            let _ = tx.send(bound.0);
        }
    }
}

#[derive(Resource, Default)]
struct PeerEvents {
    connected: Vec<(Entity, SocketAddr)>,
    disconnected: Vec<Entity>,
    alpns: Vec<Option<Vec<u8>>>,
    shutdown_on_disconnect: bool,
}

fn echo_frames(
    mut connected: MessageReader<QuicPeerConnected>,
    mut frames: MessageReader<QuicFrameReceived>,
    mut disconnected: MessageReader<QuicPeerDisconnected>,
    peers: Query<&QuicPeer>,
    mut events: ResMut<PeerEvents>,
    mut send_frame: MessageWriter<QuicSendFrame>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for event in connected.read() {
        events.connected.push((event.peer, event.remote_addr));
        if let Ok(peer) = peers.get(event.peer) {
            events.alpns.push(peer.alpn.clone());
        }
    }
    for frame in frames.read() {
        assert!(peers.get(frame.peer).is_ok());
        if frame.payload.as_ref() == b"stop" {
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: Some(frame.stream_id),
                payload: Bytes::from_static(b"bye"),
            });
            shutdown.write(ShutdownRequest::default());
        } else {
            let mut reply = b"echo:".to_vec();
            reply.extend_from_slice(&frame.payload);
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: Some(frame.stream_id),
                payload: Bytes::from(reply),
            });
        }
    }
    for event in disconnected.read() {
        events.disconnected.push(event.peer);
        if events.shutdown_on_disconnect {
            shutdown.write(ShutdownRequest::default());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn framed_roundtrip_and_peer_lifecycle_clean_up_on_disconnect() {
    let identity = test_identity();
    let server_config = QuicServerConfig::try_from(&identity).unwrap().0;
    let (addr_tx, addr_rx) = oneshot::channel();
    let mut runner = HeadlessTokioRunner::new(Handle::current())
        .with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((TimePlugin, QuicServerPlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .insert_resource(PeerEvents {
            shutdown_on_disconnect: true,
            ..Default::default()
        })
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            echo_frames
                .after(QuicServerSet::Receive)
                .before(QuicServerSet::Reap),
        );
    app.world_mut().spawn(QuicServer::from((
        "127.0.0.1:0".parse().unwrap(),
        server_config,
    )));

    let client_identity = identity.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let client = test_client(&client_identity, addr);
        let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = LengthPrefixed::from(1024 * 1024);

        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"hello",
        }
        .await
        .unwrap();
        let first = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();
        assert_eq!(first, b"echo:hello");

        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"world",
        }
        .await
        .unwrap();
        let second = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();
        assert_eq!(second, b"echo:world");

        conn.close(0u32.into(), b"done");
        client.wait_idle().await;
    });

    let started = Instant::now();
    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    client_task.await.unwrap();

    let events = app.world().resource::<PeerEvents>();
    assert_eq!(events.connected.len(), 1);
    assert_eq!(events.disconnected.len(), 1);
    assert_eq!(events.connected[0].0, events.disconnected[0]);
    assert_eq!(events.alpns, vec![Some(ALPN.to_vec())]);
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<QuicPeer>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn max_peers_refuses_excess_and_recovers_after_disconnect() {
    let identity = test_identity();
    let server_spec = QuicServer {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        server_config: Some(QuicServerConfig::try_from(&identity).unwrap().0),
        max_peers: 0,
        handshake_timeout: Duration::from_secs(5),
        max_frame_bytes: 64 * 1024,
        ..Default::default()
    };

    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((TimePlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .init_resource::<PeerEvents>()
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            echo_frames
                .after(QuicServerSet::Receive)
                .before(QuicServerSet::Reap),
        );
    app.world_mut().spawn(server_spec);

    let client_identity = identity.clone();
    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let client_a = test_client(&client_identity, addr);
        let conn_a = client_a.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = LengthPrefixed::from(64 * 1024);
        let (mut send_a, mut recv_a) = conn_a.open_bi().await.unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send_a,
            body: b"first",
        }
        .await
        .unwrap();
        assert_eq!(
            LengthPrefixedRead {
                codec,
                reader: &mut recv_a,
            }
            .await
            .unwrap()
            .unwrap(),
            b"echo:first"
        );

        let client_b = test_client(&client_identity, addr);
        let refused = client_b.connect(addr, "localhost").unwrap().await;
        assert!(
            refused.is_err(),
            "second peer must be refused at max_peers=1"
        );

        conn_a.close(0u32.into(), b"bye");
        client_a.wait_idle().await;

        let deadline = Instant::now() + Duration::from_secs(3);
        let conn_c = loop {
            let client_c = test_client(&client_identity, addr);
            if let Ok(conn) = client_c.connect(addr, "localhost").unwrap().await {
                break (client_c, conn);
            }
            assert!(Instant::now() < deadline, "peer slot never recovered");
            sleep(Duration::from_millis(15)).await;
        };
        let (mut send_c, mut recv_c) = conn_c.1.open_bi().await.unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send_c,
            body: b"recovered",
        }
        .await
        .unwrap();
        assert_eq!(
            LengthPrefixedRead {
                codec,
                reader: &mut recv_c,
            }
            .await
            .unwrap()
            .unwrap(),
            b"echo:recovered"
        );
        conn_c.1.close(0u32.into(), b"done");
        conn_c.0.wait_idle().await;
        let _ = driver_handle.shutdown_tx.try_send(());
    });

    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    client_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rate_limit_sheds_excess_connections_from_same_ip_deterministically() {
    let identity = test_identity();
    let clock = Clock::from(1_000);
    let policy = RateLimitPolicy::from((2, 1));
    let server_spec = QuicServer {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        server_config: Some(QuicServerConfig::try_from(&identity).unwrap().0),
        rate_limit: Some(policy),
        ..Default::default()
    };

    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive));
    app.world_mut().spawn(server_spec);

    let client_identity = identity.clone();
    let test_clock = clock.clone();
    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();

        let c1 = test_client(&client_identity, addr);
        let conn1 = c1.connect(addr, "localhost").unwrap().await.unwrap();
        let c2 = test_client(&client_identity, addr);
        let conn2 = c2.connect(addr, "localhost").unwrap().await.unwrap();

        let c3 = test_client(&client_identity, addr);
        let limited = c3.connect(addr, "localhost").unwrap().await;
        assert!(
            limited.is_err(),
            "third burst connection must be rate-limited"
        );

        let _ = ClockAdvanced::from((&*test_clock, Duration::from_secs(1)));

        let c4 = test_client(&client_identity, addr);
        let conn4 = c4.connect(addr, "localhost").unwrap().await.unwrap();

        conn1.close(0u32.into(), b"done");
        conn2.close(0u32.into(), b"done");
        conn4.close(0u32.into(), b"done");
        c1.wait_idle().await;
        c2.wait_idle().await;
        c4.wait_idle().await;
        let _ = driver_handle.shutdown_tx.try_send(());
    });

    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    client_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn graceful_shutdown_drains_active_peer_and_honors_timeout() {
    let identity = test_identity();
    let (addr_tx, addr_rx) = oneshot::channel();
    let mut runner = HeadlessTokioRunner::new(Handle::current())
        .with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((TimePlugin, ShutdownPlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .init_resource::<PeerEvents>()
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            echo_frames
                .after(QuicServerSet::Receive)
                .before(QuicServerSet::Reap),
        );
    app.world_mut().spawn(QuicServer::from((
        "127.0.0.1:0".parse().unwrap(),
        QuicServerConfig::try_from(&identity).unwrap().0,
    )));

    let client_identity = identity.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let client = test_client(&client_identity, addr);
        let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = LengthPrefixed::from(1024 * 1024);
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"stop",
        }
        .await
        .unwrap();
        let reply = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reply, b"bye");
        conn.close(0u32.into(), b"done");
        client.wait_idle().await;
        addr
    });

    let started = Instant::now();
    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    let addr = client_task.await.unwrap();

    let probe = test_client(&identity, addr);
    let rejected = timeout(
        Duration::from_millis(250),
        probe.connect(addr, "localhost").unwrap(),
    )
    .await;
    assert!(
        rejected.is_err() || rejected.unwrap().is_err(),
        "endpoint must reject connections after shutdown"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_timeout_force_closes_stalled_peer() {
    let identity = test_identity();
    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.insert_resource(ShutdownTimeout(Duration::from_millis(80)))
        .add_plugins((TimePlugin, ShutdownPlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive));
    app.world_mut().spawn(QuicServer::from((
        "127.0.0.1:0".parse().unwrap(),
        QuicServerConfig::try_from(&identity).unwrap().0,
    )));

    let client_identity = identity.clone();
    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let client = test_client(&client_identity, addr);
        let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
        let _ = driver_handle.shutdown_tx.try_send(());
        let closed = timeout(Duration::from_secs(2), conn.closed()).await;
        assert!(
            closed.is_ok(),
            "stalled peer should be closed on shutdown timeout"
        );
    });

    let started = Instant::now();
    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(2));
    client_task.await.unwrap();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<QuicPeer>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[derive(Component)]
struct RawEchoStarted;

fn serve_raw_connections(
    peers: Query<(Entity, &QuicPeer), Without<RawEchoStarted>>,
    runtime: Res<QuicRuntime>,
    mut commands: Commands,
) {
    for (entity, peer) in &peers {
        let connection = peer.connection.clone();
        let task = AsyncTaskHandle::from(runtime.0.spawn(async move {
            let codec = FrameStream::from(64 * 1024);
            let Ok((mut send, mut recv)) = connection.accept_bi().await else {
                return;
            };
            if let Ok(frame) = (FrameStreamAccept {
                stream: codec,
                reader: &mut recv,
            })
            .await
            {
                let response = Frame {
                    message_type: MessageType::CONTROL_RESPONSE,
                    body: frame.body,
                };
                let _ = FrameStreamOpen {
                    stream: codec,
                    writer: &mut send,
                    frame: &response,
                }
                .await;
                let _ = send.finish();
            }
        }));
        commands.entity(entity).insert(RawEchoStarted);
        commands.spawn((ChildOf(entity), task));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn raw_connection_mode_exposes_quinn_connection_for_custom_protocols() {
    let identity = test_identity();
    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((TimePlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            serve_raw_connections
                .after(QuicServerSet::Receive)
                .before(QuicServerSet::Reap),
        );
    let server_spec = QuicServer {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        server_config: Some(QuicServerConfig::try_from(&identity).unwrap().0),
        framed_streams: false,
        ..Default::default()
    };
    app.world_mut().spawn(server_spec);

    let client_identity = identity.clone();
    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let addr = addr_rx.await.unwrap();
        let client = test_client(&client_identity, addr);
        let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = FrameStream::from(64 * 1024);
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        FrameStreamOpen {
            stream: codec,
            writer: &mut send,
            frame: &Frame {
                message_type: MessageType::CONTROL_REQUEST,
                body: b"raw-ping".to_vec(),
            },
        }
        .await
        .unwrap();
        send.finish().unwrap();
        let reply = FrameStreamAccept {
            stream: codec,
            reader: &mut recv,
        }
        .await
        .unwrap();
        assert_eq!(reply.message_type, MessageType::CONTROL_RESPONSE);
        assert_eq!(reply.body, b"raw-ping");
        conn.close(0u32.into(), b"done");
        client.wait_idle().await;
        let _ = driver_handle.shutdown_tx.try_send(());
    });

    assert_eq!(runner.run_async(&mut app).await, AppExit::Success);
    client_task.await.unwrap();
}

#[test]
fn missing_runtime_records_server_error() {
    let identity = test_identity();
    let mut app = App::new();
    app.add_plugins((TimePlugin, QuicServerPlugin));
    let server = app
        .world_mut()
        .spawn(QuicServer::from((
            "127.0.0.1:0".parse().unwrap(),
            QuicServerConfig::try_from(&identity).unwrap().0,
        )))
        .id();
    app.update();
    assert!(app.world().get::<QuicServerBound>(server).is_none());
    let error = app.world().get::<QuicServerError>(server).unwrap();
    assert!(error.0.contains("tokio runtime"));
}

#[derive(Resource, Default)]
struct OversizedSendChecks {
    checked: bool,
    rejections: Vec<(Option<u64>, usize)>,
}

fn check_oversized_send(
    mut frames: MessageReader<QuicFrameReceived>,
    mut checks: ResMut<OversizedSendChecks>,
    mut send_frame: MessageWriter<QuicSendFrame>,
) {
    for frame in frames.read() {
        if !checks.checked {
            checks.checked = true;
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: Some(frame.stream_id),
                payload: Bytes::from(vec![b'x'; 17]),
            });
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: None,
                payload: Bytes::from(vec![b'x'; 17]),
            });
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: Some(frame.stream_id),
                payload: Bytes::from_static(b"0123456789abcdef"),
            });
        }
    }
}

fn collect_rejections(
    mut rejected: MessageReader<QuicSendRejected>,
    mut checks: ResMut<OversizedSendChecks>,
) {
    for event in rejected.read() {
        checks
            .rejections
            .push((event.stream_id, event.payload_bytes));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_send_frame_enforces_max_frame_bytes() {
    let identity = test_identity();
    let server_spec = QuicServer {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        server_config: Some(QuicServerConfig::try_from(&identity).unwrap().0),
        max_frame_bytes: 16,
        ..Default::default()
    };

    let (addr_tx, addr_rx) = oneshot::channel();
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((TimePlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(Handle::current()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .init_resource::<OversizedSendChecks>()
        .add_systems(Update, publish_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            (
                check_oversized_send
                    .after(QuicServerSet::Receive)
                    .before(QuicServerSet::Reap),
                collect_rejections.after(QuicServerSet::Reap),
            ),
        );
    app.world_mut().spawn(server_spec);

    struct ShutdownOnDrop(RunnerHandle);

    impl Drop for ShutdownOnDrop {
        fn drop(&mut self) {
            let _ = self.0.shutdown_tx.try_send(());
        }
    }

    let client_identity = identity.clone();
    let driver_handle = handle.clone();
    let client_task = tokio::spawn(async move {
        let _guard = ShutdownOnDrop(driver_handle);
        let addr = addr_rx.await.unwrap();
        let client = test_client(&client_identity, addr);
        let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = LengthPrefixed::from(64);
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"ping",
        }
        .await
        .unwrap();
        let reply = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reply, b"0123456789abcdef");
        conn.close(0u32.into(), b"done");
        client.wait_idle().await;
    });

    let exit = timeout(Duration::from_secs(15), runner.run_async(&mut app))
        .await
        .expect("runner did not finish before timeout");
    assert_eq!(exit, AppExit::Success);
    client_task.await.unwrap();

    let checks = app.world().resource::<OversizedSendChecks>();
    assert_eq!(checks.rejections.len(), 2);
    assert!(checks.rejections[0].0.is_some());
    assert_eq!(checks.rejections[0].1, 17);
    assert_eq!(checks.rejections[1], (None, 17));
}
