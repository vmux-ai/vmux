use std::io;
use std::net::SocketAddr;

use tokio::sync::mpsc;
use tokio::task::{JoinHandle, JoinSet};
use vmux_transport::quic::endpoint::QuicServerEndpoint;

use super::*;

fn spawn_with_identity(
    state: RemoteState,
    address: SocketAddr,
    identity: SelfSignedIdentity,
    liveness: watch::Receiver<bool>,
) -> io::Result<(JoinHandle<()>, SocketAddr, mpsc::UnboundedReceiver<()>)> {
    let endpoint = QuicServerEndpoint::try_from((&identity, address))
        .map_err(io::Error::other)?
        .0;
    let bound = endpoint.local_addr()?;
    tracing::info!(
        port = bound.port(),
        fingerprint = %identity.fingerprint,
        "remote quic: listening"
    );

    let (accepted, accepted_inbox) = mpsc::unbounded_channel();
    let handle = tokio::spawn(async move {
        let mut stopping = liveness.clone();
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = stopping.wait_for(|live| !*live) => break,
                incoming = endpoint.accept() => {
                    let Some(incoming) = incoming else { break; };
                    let state = state.clone();
                    let liveness = liveness.clone();
                    let accepted = accepted.clone();
                    connections.spawn(async move {
                        let mut stopped = liveness.clone();
                        tokio::select! {
                            connected = incoming => {
                                if let Ok(connection) = connected {
                                    let _ = accepted.send(());
                                    RemoteConnection::new(connection, state, liveness).serve().await;
                                }
                            }
                            _ = async { let _ = stopped.wait_for(|live| !*live).await; } => {}
                        }
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
        endpoint.close(u32::from(CloseCode::RemoteDisabled).into(), b"remote off");
        while connections.join_next().await.is_some() {}
        endpoint.wait_idle().await;
    });
    Ok((handle, bound, accepted_inbox))
}

#[cfg(test)]
pub(crate) mod live {
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::task::Waker;
    use std::thread;
    use std::time::Instant;

    use bevy_app::App;
    use bevy_ecs::prelude::Name;
    use rkyv::rancor;
    use tokio::sync::{Mutex, mpsc, oneshot};
    use tokio::task::JoinHandle;
    use tokio::time;
    use vmux_api::protocol::{SharedEvent, SharedFailure, SharedMessage, SharedResponse};
    use vmux_ecs::channel::SpawnReceiver;
    use vmux_transport::DeviceId;
    use vmux_transport::framing::FrameBody;
    use vmux_transport::quic::endpoint::{
        QuicClientEndpoint, QuicServerEndpoint, SelfSignedIdentity, Trust,
    };
    use vmux_transport::quic::tunnel::TunnelSocket;
    use vmux_transport::service::RemoteDriverHandle;

    use super::super::*;
    use super::spawn_with_identity;
    use crate::RemoteAuthorizationStore;
    use crate::remote::authorization::{AuthorizationAuthorityBundle, RemoteAuthPlugin};
    use crate::storage::authorization::{AuthenticateDevice, RevokeDeviceFn};
    use crate::wake::ServiceWake;

    pub(crate) struct ClosedRemote;

    impl From<ClosedRemote> for RemoteDriverHandle {
        fn from(_: ClosedRemote) -> Self {
            Self::from((
                |request| async move {
                    match request {
                        SharedMessage::ListSessions => SharedResponse::Sessions(Vec::new()),
                        _ => SharedResponse::Failed(SharedFailure::NotFound),
                    }
                },
                |_sid| async { None },
                |_sid, event| async move { Some(event) },
                |_sid| async { None },
            ))
        }
    }

    struct Harness {
        _directory: vmux_test::TempDir,
        address: SocketAddr,
        fingerprint: String,
        authorization_store: RemoteAuthorizationStore,
        _authorization_runtime: Option<thread::JoinHandle<()>>,
        liveness: watch::Sender<bool>,
        listener: Option<JoinHandle<()>>,
        accepted: Mutex<mpsc::UnboundedReceiver<()>>,
    }

    impl Harness {
        fn start() -> Self {
            let directory = vmux_test::TempDir::new("vmux-svc-quic").unwrap();
            let authorization_store =
                RemoteAuthorizationStore::from(directory.join("authorizations.ron"));
            crate::RemoteAuthorizationStoreIo(&authorization_store)
                .ensure()
                .unwrap();
            let (wake, mut wake_inbox) = mpsc::unbounded_channel();
            let (authorizations, auth_receivers) =
                RemoteAuthorizations::open_with_waker(Waker::from(ServiceWake(wake)));
            let authorization_runtime = (
                AuthorizationAuthorityBundle::from(authorization_store.path.clone()),
                auth_receivers,
            );
            let authorization_runtime = thread::spawn(move || {
                let mut authorization_app = App::new();
                authorization_app.add_plugins((
                    (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                    RemoteAuthPlugin,
                ));
                let entity = authorization_app
                    .world_mut()
                    .spawn((Name::new("remote authorizations"), authorization_runtime))
                    .id();
                authorization_app.update();
                while wake_inbox.blocking_recv().is_some() {
                    authorization_app.update();
                    if authorization_app
                        .world()
                        .get::<SpawnReceiver<AuthenticateDevice>>(entity)
                        .is_none_or(|receiver| receiver.is_disconnected())
                    {
                        break;
                    }
                }
            });
            let (session_wake, _) = mpsc::unbounded_channel();
            let (session_senders, _) =
                SessionSenders::open_with_waker(Waker::from(ServiceWake(session_wake.clone())));
            let sessions = SessionPublisher::from((session_senders, session_wake));
            let state = RemoteState {
                device_id: DeviceId::from(uuid::Uuid::new_v4().to_string()),
                relay_token: Arc::from("a1.aabb.ccdd"),
                authorizations: authorizations.clone(),
                remote: RemoteDriverHandle::from(ClosedRemote),
                sessions,
            };
            let identity =
                SelfSignedIdentity::try_from(vec!["localhost".into()]).expect("identity");
            let fingerprint = identity.fingerprint.clone();
            let (liveness_tx, liveness_rx) = watch::channel(true);
            let (handle, address, accepted) = spawn_with_identity(
                state,
                (Ipv4Addr::LOCALHOST, 0).into(),
                identity,
                liveness_rx,
            )
            .expect("listener");
            Self {
                _directory: directory,
                address,
                fingerprint,
                authorization_store,
                _authorization_runtime: Some(authorization_runtime),
                liveness: liveness_tx,
                listener: Some(handle),
                accepted: Mutex::new(accepted),
            }
        }

        async fn stop(&mut self) {
            self.liveness.send_replace(false);
            if let Some(mut listener) = self.listener.take() {
                time::timeout(Duration::from_secs(5), &mut listener)
                    .await
                    .expect("listener drain timed out")
                    .expect("listener panicked");
            }
            let until = Instant::now() + Duration::from_secs(5);
            while self
                ._authorization_runtime
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
            {
                assert!(
                    Instant::now() < until,
                    "authorization fixture did not drain"
                );
                time::sleep(Duration::from_millis(1)).await;
            }
            if let Some(thread) = self._authorization_runtime.take() {
                thread.join().unwrap();
            }
        }

        async fn connect(
            &self,
            client_id: &DeviceId,
            credential: ClientCredential,
        ) -> Result<(quinn::Connection, SessionAccepted), quinn::ConnectionError> {
            let trust = Trust::Desktop {
                fingerprint: self.fingerprint.clone(),
            };
            let endpoint = QuicClientEndpoint::try_from((&trust, self.address))
                .expect("client endpoint")
                .0;
            let connection = endpoint
                .connect(self.address, "localhost")
                .expect("dial")
                .await?;

            let (mut send, mut recv) = connection.open_bi().await.expect("setup stream");
            let setup = ClientSetup {
                client_id: client_id.clone(),
                credential,
            };
            let frame = Frame::try_from((MessageType::CLIENT_SETUP, &setup)).expect("encode");
            FrameStreamOpen {
                stream: FrameStream::SETUP,
                writer: &mut send,
                frame: &frame,
            }
            .await
            .expect("write setup");
            send.finish().expect("finish setup");

            match (FrameStreamAccept {
                stream: FrameStream::SETUP,
                reader: &mut recv,
            })
            .await
            {
                Ok(frame) => {
                    let accepted = JsonFrame::<SessionAccepted>::try_from((
                        &frame,
                        MessageType::SESSION_ACCEPTED,
                    ))
                    .expect("accepted")
                    .0;
                    Ok((connection, accepted))
                }
                Err(_) => Err(connection
                    .close_reason()
                    .unwrap_or(quinn::ConnectionError::LocallyClosed)),
            }
        }

        async fn pair(&self, client_id: &DeviceId) -> (quinn::Connection, String) {
            let io = crate::RemoteAuthorizationStoreIo(&self.authorization_store);
            let pairing_token = String::try_from(&io).unwrap();
            let (connection, accepted) = self
                .connect(client_id, ClientCredential::Pairing(pairing_token))
                .await
                .expect("pairing handshake");
            (connection, accepted.device_token.expect("device token"))
        }
    }

    async fn request(connection: &quinn::Connection, message: SharedMessage) -> SharedResponse {
        let (mut send, mut recv) = connection.open_bi().await.expect("control stream");
        let body = rkyv::to_bytes::<rancor::Error>(&message).expect("encode");
        let frame = Frame {
            message_type: MessageType::CONTROL_REQUEST,
            body: body.to_vec(),
        };
        FrameStreamOpen {
            stream: FrameStream::CONTROL,
            writer: &mut send,
            frame: &frame,
        }
        .await
        .expect("write request");
        send.finish().expect("finish request");

        let answer = FrameStreamAccept {
            stream: FrameStream::CONTROL,
            reader: &mut recv,
        }
        .await
        .expect("response");
        let FrameBody(body) = FrameBody::try_from((&answer, MessageType::CONTROL_RESPONSE))
            .expect("a control stream answers with a control response");
        rkyv::from_bytes::<SharedResponse, rancor::Error>(body).expect("decode")
    }

    async fn read_event(recv: &mut quinn::RecvStream) -> Option<SharedEvent> {
        let frame = FrameStreamAccept {
            stream: FrameStream::CONTROL,
            reader: recv,
        }
        .await
        .ok()?;
        let FrameBody(body) = FrameBody::try_from((&frame, MessageType::SESSION_EVENT)).ok()?;
        rkyv::from_bytes::<SharedEvent, rancor::Error>(body).ok()
    }

    #[tokio::test]
    async fn off_closes_a_connection_waiting_for_its_setup_stream() {
        let mut harness = Harness::start();
        let trust = Trust::Desktop {
            fingerprint: harness.fingerprint.clone(),
        };
        let endpoint = QuicClientEndpoint::try_from((&trust, harness.address))
            .unwrap()
            .0;
        let connection = endpoint
            .connect(harness.address, "localhost")
            .unwrap()
            .await
            .unwrap();
        harness.accepted.lock().await.recv().await.unwrap();
        harness.liveness.send_replace(false);
        let closed = time::timeout(Duration::from_secs(2), connection.closed())
            .await
            .unwrap();
        let quinn::ConnectionError::ApplicationClosed(closed) = closed else {
            panic!("unexpected close: {closed:?}");
        };
        assert_eq!(
            closed.error_code.into_inner(),
            u32::from(CloseCode::RemoteDisabled) as u64
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn off_refuses_a_partially_received_setup_without_admitting_a_session() {
        let mut harness = Harness::start();
        let trust = Trust::Desktop {
            fingerprint: harness.fingerprint.clone(),
        };
        let endpoint = QuicClientEndpoint::try_from((&trust, harness.address))
            .unwrap()
            .0;
        let connection = endpoint
            .connect(harness.address, "localhost")
            .unwrap()
            .await
            .unwrap();
        harness.accepted.lock().await.recv().await.unwrap();
        let (mut send, _recv) = connection.open_bi().await.unwrap();
        send.write_all(&[0]).await.unwrap();
        harness.liveness.send_replace(false);
        let closed = time::timeout(Duration::from_secs(2), connection.closed())
            .await
            .unwrap();
        let quinn::ConnectionError::ApplicationClosed(closed) = closed else {
            panic!("unexpected close: {closed:?}");
        };
        assert_eq!(
            closed.error_code.into_inner(),
            u32::from(CloseCode::RemoteDisabled) as u64
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn off_drains_an_admitted_connection_and_a_partial_control_request() {
        let mut harness = Harness::start();
        let (connection, _) = harness.pair(&DeviceId::from("test-device")).await;
        let (mut send, _recv) = connection.open_bi().await.unwrap();
        send.write_all(&[0]).await.unwrap();
        harness.liveness.send_replace(false);
        let closed = time::timeout(Duration::from_secs(2), connection.closed())
            .await
            .unwrap();
        let quinn::ConnectionError::ApplicationClosed(closed) = closed else {
            panic!("unexpected close: {closed:?}");
        };
        assert_eq!(
            closed.error_code.into_inner(),
            u32::from(CloseCode::RemoteDisabled) as u64
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn subscribing_to_an_unknown_session_closes_rather_than_hangs() {
        let mut harness = Harness::start();
        let (connection, _) = harness.pair(&DeviceId::from("test-device")).await;

        let (mut send, mut recv) = connection.open_bi().await.expect("stream");
        let body = rkyv::to_bytes::<rancor::Error>(&SharedMessage::AgentAttach {
            sid: "ghost".into(),
        })
        .expect("encode");
        FrameStreamOpen {
            stream: FrameStream::CONTROL,
            writer: &mut send,
            frame: &Frame {
                message_type: MessageType::SESSION_EVENTS,
                body: body.to_vec(),
            },
        }
        .await
        .expect("write");
        send.finish().expect("finish");

        let closed = time::timeout(Duration::from_secs(5), async {
            read_event(&mut recv).await
        })
        .await;

        assert!(
            matches!(closed, Ok(None)),
            "an unknown session must close the stream, not leave the client waiting"
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn a_frame_of_a_foreign_type_is_not_answered_as_a_control_request() {
        let mut harness = Harness::start();
        let (connection, _) = harness.pair(&DeviceId::from("test-device")).await;

        let (mut send, mut recv) = connection.open_bi().await.expect("stream");
        let body = rkyv::to_bytes::<rancor::Error>(&SharedMessage::ListSessions)
            .expect("encode")
            .to_vec();
        FrameStreamOpen {
            stream: FrameStream::CONTROL,
            writer: &mut send,
            frame: &Frame {
                message_type: MessageType(0x0999),
                body,
            },
        }
        .await
        .expect("write");
        send.finish().expect("finish");

        let answered = time::timeout(Duration::from_secs(2), recv.read_to_end(1024 * 1024)).await;

        assert!(answered.is_ok(), "it must not hang, got {answered:?}");
        let Ok(read) = answered else {
            unreachable!("checked above")
        };
        assert!(
            read.is_err(),
            "a refused stream must reset, not finish clean — a clean empty finish is what a \
             subscription to a session that does not exist looks like, so the peer could not \
             tell the two apart. Got {read:?}"
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn a_paired_client_can_list_sessions() {
        let mut harness = Harness::start();

        let (connection, _) = harness.pair(&DeviceId::from("test-device")).await;
        let response = request(&connection, SharedMessage::ListSessions).await;

        assert!(
            matches!(response, SharedResponse::Sessions(ref sessions) if sessions.is_empty()),
            "expected a typed session list, got {response:?}"
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn a_wrong_token_is_closed_with_unauthorized() {
        let mut harness = Harness::start();

        match harness
            .connect(
                &DeviceId::from("test-device"),
                ClientCredential::Pairing("wrong-token".to_string()),
            )
            .await
        {
            Err(quinn::ConnectionError::ApplicationClosed(closed)) => assert_eq!(
                closed.error_code.into_inner(),
                u32::from(CloseCode::Unauthorized) as u64,
                "a bad token must close with Unauthorized, not a generic error"
            ),
            other => panic!("expected an Unauthorized close, got {other:?}"),
        }
        harness.stop().await;
    }

    #[tokio::test]
    async fn one_connection_serves_repeated_requests() {
        let mut harness = Harness::start();

        let (connection, _) = harness.pair(&DeviceId::from("test-device")).await;

        for _ in 0..3 {
            let response = request(&connection, SharedMessage::ListSessions).await;
            assert!(matches!(response, SharedResponse::Sessions(_)));
        }
        harness.stop().await;
    }

    #[tokio::test]
    async fn a_device_token_reconnects_after_the_pairing_token_rotates() {
        let mut harness = Harness::start();
        let client = DeviceId::from("test-device");
        let (_, device_token) = harness.pair(&client).await;

        let (_, accepted) = harness
            .connect(&client, ClientCredential::Device(device_token))
            .await
            .expect("device handshake");

        assert_eq!(accepted.device_token, None);
        harness.stop().await;
    }

    #[tokio::test]
    async fn revocation_closes_an_existing_connection() {
        let mut harness = Harness::start();
        let client = DeviceId::from("test-device");
        let (connection, _) = harness.pair(&client).await;

        assert!(
            RevokeDeviceFn::from(&crate::RemoteAuthorizationStoreIo(
                &harness.authorization_store
            ))(&client)
            .unwrap()
        );
        let closed = time::timeout(Duration::from_secs(5), connection.closed())
            .await
            .expect("revocation close timeout");

        let quinn::ConnectionError::ApplicationClosed(closed) = closed else {
            panic!("expected application close, got {closed:?}")
        };
        assert_eq!(
            closed.error_code.into_inner(),
            u32::from(CloseCode::Unauthorized) as u64
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn inner_endpoint_accept_exits_and_closes_control_when_liveness_stops() {
        let identity = SelfSignedIdentity::try_from(vec!["localhost".into()]).expect("self-signed");
        let server = QuicServerEndpoint::try_from((&identity, (Ipv4Addr::LOCALHOST, 0).into()))
            .expect("listen")
            .0;
        let address = server.local_addr().expect("local addr");
        let fingerprint = identity.fingerprint.clone();

        let (peer_tx, peer_rx) = oneshot::channel();
        let server_task = tokio::spawn(async move {
            let incoming = server.accept().await.expect("incoming");
            let connection = incoming.await.expect("connect");
            let _ = peer_tx.send(connection);
        });

        let trust = Trust::Desktop { fingerprint };
        let client = QuicClientEndpoint::try_from((&trust, address))
            .expect("client")
            .0;
        let control = client
            .connect(address, "localhost")
            .expect("dial")
            .await
            .expect("connect");
        let peer_control = peer_rx.await.expect("peer control");
        server_task.await.expect("server task");

        let socket = TunnelSocket::from(control.clone());
        let inner = InnerEndpoint::try_from((socket.into(), &identity)).expect("inner endpoint");
        let directory = vmux_test::TempDir::new("vmux-svc-quic-stop").expect("tempdir");
        let store = RemoteAuthorizationStore::from(directory.join("authorizations.ron"));
        crate::RemoteAuthorizationStoreIo(&store)
            .ensure()
            .expect("ensure store");
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (authorizations, _runtime) =
            RemoteAuthorizations::open_with_waker(Waker::from(ServiceWake(wake.clone())));
        let (session_senders, _channels) =
            SessionSenders::open_with_waker(Waker::from(ServiceWake(wake.clone())));
        let sessions = SessionPublisher::from((session_senders, wake));
        let state = RemoteState {
            device_id: DeviceId::from("desk-stop-test"),
            relay_token: Arc::from("a1.1111.2222"),
            authorizations,
            remote: RemoteDriverHandle::from(ClosedRemote),
            sessions: sessions.clone(),
        };
        let (liveness_tx, liveness_rx) = watch::channel(true);

        let accept_task = tokio::spawn(async move {
            let _lease = RegistrationLease::from(&state.sessions);
            AcceptEndpointFn::from(&inner)(state, liveness_rx, control).await;
        });

        let until = Instant::now() + Duration::from_secs(2);
        while !sessions.registered.load(Ordering::Acquire) {
            assert!(
                Instant::now() < until,
                "registration lease was not acquired"
            );
            time::sleep(Duration::from_millis(5)).await;
        }

        liveness_tx.send_replace(false);
        time::timeout(Duration::from_secs(2), accept_task)
            .await
            .expect("InnerEndpoint::accept hung after liveness stopped")
            .expect("accept task panicked");
        assert!(
            !sessions.registered.load(Ordering::Acquire),
            "registration lease must drop when accept exits"
        );

        let closed = time::timeout(Duration::from_secs(2), peer_control.closed())
            .await
            .expect("peer control connection was not closed");
        let quinn::ConnectionError::ApplicationClosed(frame) = closed else {
            panic!("expected application close on control connection, got {closed:?}");
        };
        assert_eq!(
            frame.error_code.into_inner(),
            u32::from(CloseCode::RemoteDisabled) as u64
        );
    }
}

#[test]
fn each_rejection_carries_a_distinct_close_code() {
    let codes = [
        Rejection::Unauthorized,
        Rejection::RemoteDisabled,
        Rejection::Malformed,
    ]
    .map(|rejection| u32::from(rejection.close_code()));
    let mut unique = codes.to_vec();
    unique.sort_unstable();
    unique.dedup();

    assert_eq!(unique.len(), codes.len());
}
