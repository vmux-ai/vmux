use std::future::poll_fn;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use quinn::AsyncUdpSocket;
use quinn::udp::RecvMeta;
use tokio::time::timeout;
use vmux_transport::quic::endpoint::{
    QuicClientEndpoint, QuicServerEndpoint, SelfSignedIdentity, Trust,
};
use vmux_transport::quic::tunnel::TunnelSocket;

struct TestRelay {
    identity: SelfSignedIdentity,
    address: SocketAddr,
    endpoint: quinn::Endpoint,
}

impl TestRelay {
    fn start() -> Self {
        let identity = SelfSignedIdentity::try_from(vec!["localhost".into(), "127.0.0.1".into()])
            .expect("generate identity");
        let endpoint = QuicServerEndpoint::try_from((&identity, (Ipv4Addr::LOCALHOST, 0).into()))
            .expect("bind server")
            .0;
        let address = endpoint.local_addr().expect("local addr");
        Self {
            identity,
            address,
            endpoint,
        }
    }
    fn trust(&self) -> Trust {
        Trust::Desktop {
            fingerprint: self.identity.fingerprint.clone(),
        }
    }
}

#[tokio::test]
async fn a_closed_control_connection_reports_an_error_quinn_will_not_swallow() {
    let relay = TestRelay::start();
    let trust: Trust = relay.trust();
    let server = relay.endpoint;
    let accepting = tokio::spawn(async move {
        match timeout(Duration::from_secs(5), server.accept()).await {
            Ok(Some(incoming)) => incoming.await.is_ok(),
            _ => false,
        }
    });

    let client = QuicClientEndpoint::try_from((&trust, relay.address))
        .expect("bind client")
        .0;
    let control = timeout(
        Duration::from_secs(5),
        client.connect(relay.address, "localhost").expect("dial"),
    )
    .await
    .expect("client did not settle")
    .expect("handshake should succeed against the paired certificate");
    assert!(accepting.await.expect("accept task"));

    let socket = Arc::new(TunnelSocket::from(control.clone()));
    control.close(0u32.into(), b"relay went away");

    let mut buffer = [0u8; 1500];
    let error = timeout(
        Duration::from_secs(5),
        poll_fn(|cx| {
            let mut bufs = [io::IoSliceMut::new(&mut buffer)];
            let mut meta = [RecvMeta::default()];
            socket.poll_recv(cx, &mut bufs, &mut meta)
        }),
    )
    .await
    .expect("poll_recv never settled on a closed control connection")
    .expect_err("a closed control connection has no datagram to report");

    assert_ne!(
        error.kind(),
        io::ErrorKind::ConnectionReset,
        "quinn retries this kind without yielding, so the endpoint driver spins instead of retiring"
    );
}
