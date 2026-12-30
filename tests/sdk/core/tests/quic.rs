use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, Update};
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::{ShutdownPlugin, ShutdownRequest};
use vmux_app::job::JobsPlugin;
use vmux_app::quic::{
    Bytes, LengthPrefixed, LengthPrefixedRead, LengthPrefixedWrite, QuicClientEndpoint,
    QuicFrameReceived, QuicPeer, QuicPeerConnected, QuicPeerDisconnected, QuicRuntime,
    QuicSendFrame, QuicServer, QuicServerBound, QuicServerConfig, QuicServerPlugin, QuicServerSet,
    RateLimitPolicy, SelfSignedIdentity, Trust,
};
use vmux_app::runner::{AppRunner, HeadlessTokioRunner};

#[derive(Resource)]
struct BoundChannel(Option<oneshot::Sender<SocketAddr>>);

#[derive(Resource, Default)]
struct PeerLog {
    connected: usize,
    disconnected: usize,
}

fn notify_bound(
    bound: Query<&QuicServerBound, Added<QuicServerBound>>,
    mut channel: ResMut<BoundChannel>,
) {
    for bound in &bound {
        if let Some(tx) = channel.0.take() {
            let _ = tx.send(bound.0);
        }
    }
}

fn serve_frames(
    mut connected: MessageReader<QuicPeerConnected>,
    mut frames: MessageReader<QuicFrameReceived>,
    mut disconnected: MessageReader<QuicPeerDisconnected>,
    peers: Query<&QuicPeer>,
    mut log: ResMut<PeerLog>,
    mut send_frame: MessageWriter<QuicSendFrame>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for _ in connected.read() {
        log.connected += 1;
    }
    for frame in frames.read() {
        assert!(peers.get(frame.peer).is_ok());
        if frame.payload.as_ref() == b"stop" {
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: Some(frame.stream_id),
                payload: Bytes::from_static(b"bye"),
            });
            shutdown.write(ShutdownRequest::success());
        } else {
            let mut body = b"ok:".to_vec();
            body.extend_from_slice(&frame.payload);
            send_frame.write(QuicSendFrame {
                peer: frame.peer,
                stream_id: None,
                payload: Bytes::from(body),
            });
        }
    }
    for _ in disconnected.read() {
        log.disconnected += 1;
    }
}

#[test]
fn quic_server_plugin_composes_with_headless_runner_and_shutdown() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let identity =
        SelfSignedIdentity::try_from(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
    let server_config = QuicServerConfig::try_from(&identity).unwrap().0;
    let (addr_tx, addr_rx) = oneshot::channel();

    let mut app = App::new();
    app.add_plugins((VmuxEcsPlugin, JobsPlugin, ShutdownPlugin, QuicServerPlugin))
        .insert_resource(QuicRuntime::from(runtime.handle().clone()))
        .insert_resource(BoundChannel(Some(addr_tx)))
        .init_resource::<PeerLog>()
        .add_systems(Update, notify_bound.in_set(QuicServerSet::Receive))
        .add_systems(
            Update,
            serve_frames
                .after(QuicServerSet::Receive)
                .before(QuicServerSet::Reap),
        )
        .set_runner(AppRunner::from(
            HeadlessTokioRunner::new(runtime.handle().clone())
                .with_housekeeping_floor(Duration::from_secs(30)),
        ));
    app.world_mut().spawn(QuicServer {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        server_config: Some(server_config),
        max_peers: 8,
        rate_limit: Some(RateLimitPolicy::per_second(16, 16)),
        ..Default::default()
    });

    let client_identity = identity.clone();
    let client = runtime.spawn(async move {
        let addr = addr_rx.await.unwrap();
        let endpoint = QuicClientEndpoint::try_from((
            &Trust::Desktop {
                fingerprint: client_identity.fingerprint.clone(),
            },
            addr,
        ))
        .unwrap()
        .0;
        let conn = endpoint.connect(addr, "localhost").unwrap().await.unwrap();
        let codec = LengthPrefixed::from(1024 * 1024);
        let (mut send, mut recv) = conn.open_bi().await.unwrap();

        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"ping",
        }
        .await
        .unwrap();
        let ping = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();
        LengthPrefixedWrite {
            codec,
            writer: &mut send,
            body: b"stop",
        }
        .await
        .unwrap();
        let stop = LengthPrefixedRead {
            codec,
            reader: &mut recv,
        }
        .await
        .unwrap()
        .unwrap();

        conn.close(0u32.into(), b"done");
        endpoint.wait_idle().await;
        (ping, stop)
    });

    let started = Instant::now();
    assert_eq!(app.run(), AppExit::Success);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "quic server should wake headless runner immediately without waiting on housekeeping floor"
    );
    let (ping, stop) = runtime.block_on(client).unwrap();
    assert_eq!(ping, b"ok:ping");
    assert_eq!(stop, b"bye");
}
