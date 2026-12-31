use std::marker::PhantomData;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::QuicClientConfig;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::ring::default_provider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::TLS13;
use tokio::time::timeout;
use vmux_transport::framing::{
    Frame, FrameStream, FrameStreamAccept, FrameStreamOpen, FrameStreamRoundTrip, JsonFrame,
};
use vmux_transport::quic::endpoint::{
    QuicClientEndpoint, QuicProbe, QuicServerEndpoint, SelfSignedIdentity, Trust,
};
use vmux_transport::{Accepted, DeviceId, MessageType, PeerRole, RelaySetup, SingleWorkerRuntime};

struct TestDesktop {
    identity: SelfSignedIdentity,
    address: SocketAddr,
    endpoint: quinn::Endpoint,
}

impl TestDesktop {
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

    async fn accept_once(endpoint: quinn::Endpoint) -> bool {
        match timeout(Duration::from_secs(5), endpoint.accept()).await {
            Ok(Some(incoming)) => incoming.await.is_ok(),
            _ => false,
        }
    }

    fn trust(&self) -> Trust {
        Trust::Desktop {
            fingerprint: self.identity.fingerprint.clone(),
        }
    }
}

#[tokio::test]
async fn the_paired_fingerprint_connects() {
    let server = TestDesktop::start();
    let accepting = tokio::spawn(TestDesktop::accept_once(server.endpoint));

    let client = QuicClientEndpoint::try_from((
        &Trust::Desktop {
            fingerprint: server.identity.fingerprint.clone(),
        },
        server.address,
    ))
    .expect("bind client")
    .0;
    let connecting = client.connect(server.address, "localhost").expect("dial");
    let connection = timeout(Duration::from_secs(5), connecting)
        .await
        .expect("client did not settle")
        .expect("handshake should succeed against the paired certificate");

    assert!(accepting.await.expect("accept task"));
    connection.close(0u32.into(), b"done");
}

#[tokio::test]
async fn a_different_certificate_is_refused() {
    let server = TestDesktop::start();
    let accepting = tokio::spawn(TestDesktop::accept_once(server.endpoint));

    let impostor = SelfSignedIdentity::try_from(vec!["localhost".into()]).expect("second identity");
    let client = QuicClientEndpoint::try_from((
        &Trust::Desktop {
            fingerprint: impostor.fingerprint.clone(),
        },
        server.address,
    ))
    .expect("bind client")
    .0;
    let connecting = client.connect(server.address, "localhost").expect("dial");
    let outcome = timeout(Duration::from_secs(5), connecting)
        .await
        .expect("client did not settle");

    assert!(
        outcome.is_err(),
        "a certificate that is not the paired one must not be accepted"
    );
    assert!(
        !accepting.await.expect("accept task"),
        "the server side must not report a completed handshake either"
    );
}

#[tokio::test]
async fn a_private_relay_with_an_untrusted_certificate_is_refused() {
    let server = TestDesktop::start();
    let accepting = tokio::spawn(TestDesktop::accept_once(server.endpoint));

    let client = QuicClientEndpoint::try_from((&Trust::Relay, server.address))
        .expect("bind client")
        .0;
    let connecting = client.connect(server.address, "localhost").expect("dial");
    let outcome = timeout(Duration::from_secs(5), connecting)
        .await
        .expect("client did not settle");

    assert!(outcome.is_err());
    assert!(!accepting.await.expect("accept task"));
}

#[tokio::test]
async fn a_peer_offering_another_alpn_is_rejected() {
    let server = TestDesktop::start();
    let _: Trust = server.trust();
    let accepting = tokio::spawn(TestDesktop::accept_once(server.endpoint));

    let mut client = quinn::Endpoint::client((Ipv4Addr::UNSPECIFIED, 0).into()).expect("bind");
    let mut crypto = rustls::ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnything))
        .with_no_client_auth();
    crypto.alpn_protocols = vec![b"not-vmux".to_vec()];
    client.set_default_client_config(quinn::ClientConfig::new(Arc::new(
        QuicClientConfig::try_from(crypto).unwrap(),
    )));

    let connecting = client.connect(server.address, "localhost").expect("dial");
    let outcome = timeout(Duration::from_secs(5), connecting)
        .await
        .expect("client did not settle");

    assert!(outcome.is_err(), "ALPN mismatch must fail the handshake");
    assert!(!accepting.await.expect("accept task"));
}

#[tokio::test]
async fn a_probe_completes_against_a_listener_that_answers_them() {
    let identity = SelfSignedIdentity::try_from(vec!["localhost".into(), "127.0.0.1".into()])
        .expect("generate identity");
    let server = QuicServerEndpoint::try_from((&identity, (Ipv4Addr::LOCALHOST, 0).into(), true))
        .expect("bind server")
        .0;
    let address = server.local_addr().expect("local addr");
    let accepting = tokio::spawn(TestDesktop::accept_once(server));

    let trust = Trust::Desktop {
        fingerprint: identity.fingerprint.clone(),
    };
    let outcome = timeout(
        Duration::from_secs(5),
        QuicProbe {
            trust: &trust,
            remote: address,
            server_name: "localhost",
        },
    )
    .await
    .expect("probe did not settle");

    assert_eq!(outcome, Ok(()));
    assert!(accepting.await.expect("accept task"));
}

#[tokio::test]
async fn an_ordinary_listener_refuses_a_probe() {
    let server = TestDesktop::start();
    let accepting = tokio::spawn(TestDesktop::accept_once(server.endpoint));

    let trust = Trust::Desktop {
        fingerprint: server.identity.fingerprint.clone(),
    };
    let outcome = timeout(
        Duration::from_secs(5),
        QuicProbe {
            trust: &trust,
            remote: server.address,
            server_name: "localhost",
        },
    )
    .await
    .expect("probe did not settle");

    assert!(outcome.is_err(), "the probe ALPN must not be offered here");
    assert!(!accepting.await.expect("accept task"));
}

#[tokio::test]
async fn frame_stream_round_trip_json_exchanges_account_messages() {
    let server = TestDesktop::start();
    let trust = server.trust();
    let address = server.address;
    let endpoint = server.endpoint;
    let responder = tokio::spawn(async move {
        let incoming = endpoint.accept().await.expect("incoming");
        let connection = incoming.await.expect("connect");
        let (mut send, mut recv) = connection.accept_bi().await.expect("bi");
        let frame = FrameStreamAccept {
            stream: FrameStream::SETUP,
            reader: &mut recv,
        }
        .await
        .expect("accept");
        let request = JsonFrame::<RelaySetup>::try_from((&frame, MessageType::ACCOUNT_REQUEST))
            .expect("decode request")
            .0;
        assert_eq!(request.device_id, DeviceId::from("acct-dev"));
        let reply = Frame::try_from((MessageType::ACCOUNT_RESPONSE, &Accepted::default())).unwrap();
        FrameStreamOpen {
            stream: FrameStream::SETUP,
            writer: &mut send,
            frame: &reply,
        }
        .await
        .expect("write reply");
        send.finish().expect("finish");
        endpoint.wait_idle().await;
    });

    let client = QuicClientEndpoint::try_from((&trust, address))
        .expect("client")
        .0;
    let connection = client
        .connect(address, "localhost")
        .expect("dial")
        .await
        .expect("connect");
    let setup = RelaySetup {
        device_id: DeviceId::from("acct-dev"),
        role: PeerRole::Client,
        token: "tok".into(),
    };
    let reply: Accepted = FrameStreamRoundTrip {
        stream: FrameStream::SETUP,
        connection: &connection,
        request_type: MessageType::ACCOUNT_REQUEST,
        request: &setup,
        response_type: MessageType::ACCOUNT_RESPONSE,
        response: PhantomData,
    }
    .await
    .expect("round trip");
    assert_eq!(reply, Accepted::default());
    connection.close(0u32.into(), b"done");
    responder.await.expect("responder");
}

#[test]
fn single_worker_runtime_executes_and_drops_cleanly() {
    let runtime = SingleWorkerRuntime::default();
    let value = runtime.block_on(async { 42usize });
    assert_eq!(value, 42);
    drop(runtime);
}

#[derive(Debug)]
struct AcceptAnything;

impl ServerCertVerifier for AcceptAnything {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
