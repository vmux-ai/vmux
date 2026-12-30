use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::task::{Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use tokio::time::Instant as TokioInstant;
use tungstenite::handshake::client::Response;
use tungstenite::http::StatusCode;
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, connect, http::HeaderValue,
    stream::MaybeTlsStream,
};

use crate::platform::BridgeStream;

use crate::protocol::{
    ApiRequest, ApiResponse, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage, BridgeHello,
    BridgeServerMessage, ExtensionApiError, ExtensionContextKind,
};

use super::connection::CounterGuard;
use super::*;

struct BridgeTest;

impl BridgeTest {
    const EXTENSION_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn connect_bridge(server: &ExtensionBridgeServer) -> WebSocket<MaybeTlsStream<TcpStream>> {
        Self::connect_with_origin(
            server,
            &format!("chrome-extension://{}", Self::EXTENSION_ID),
        )
        .unwrap()
        .0
    }

    fn connect_with_origin(
        server: &ExtensionBridgeServer,
        origin: &str,
    ) -> tungstenite::Result<(WebSocket<MaybeTlsStream<TcpStream>>, Response)> {
        let mut request = server.endpoint.as_str().into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", HeaderValue::from_str(origin).unwrap());
        connect(request)
    }

    fn send_json(
        socket: &mut WebSocket<MaybeTlsStream<TcpStream>>,
        message: &impl serde::Serialize,
    ) {
        socket
            .send(Message::Text(
                serde_json::to_string(message).unwrap().into(),
            ))
            .unwrap();
    }

    fn read_json<T: DeserializeOwned>(socket: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> T {
        loop {
            match socket.read().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Ping(payload) => socket.send(Message::Pong(payload)).unwrap(),
                _ => {}
            }
        }
    }

    fn hello(identity: &BridgeIdentity, token: String) -> BridgeClientMessage {
        BridgeClientMessage::Hello(BridgeHello {
            protocol_version: BRIDGE_PROTOCOL_VERSION,
            extension_id: identity.extension_id.clone(),
            profile_id: identity.profile_id.clone(),
            token,
            context_id: "bridge-page".into(),
            context_kind: ExtensionContextKind::BridgePage,
        })
    }

    fn recv_inbound(server: &ExtensionBridgeServer) -> BridgeInbound {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(inbound) = server.inbound_rx.try_recv() {
                return inbound;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for bridge frame"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn authenticates_and_routes_bidirectionally() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();
    let identity = server
        .identities
        .get(BridgeTest::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(
        &mut socket,
        &BridgeTest::hello(&identity, identity.token.clone()),
    );

    let ready: BridgeServerMessage = BridgeTest::read_json(&mut socket);
    assert_eq!(
        ready,
        BridgeServerMessage::Ready {
            protocol_version: BRIDGE_PROTOCOL_VERSION
        }
    );
    let request = ApiRequest {
        request_id: "r1".into(),
        namespace: "tabs".into(),
        method: "query".into(),
        arguments: serde_json::json!({}),
        caller_context: crate::protocol::ExtensionCallerContext::ServiceWorker {
            extension_id: BridgeTest::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };
    BridgeTest::send_json(
        &mut socket,
        &BridgeClientMessage::ApiRequest(request.clone()),
    );
    let inbound = BridgeTest::recv_inbound(&server);
    assert_eq!(inbound.extension_id, BridgeTest::EXTENSION_ID);
    assert_eq!(inbound.message, BridgeClientMessage::ApiRequest(request));
    <()>::try_from(BridgeSend {
        sessions: &server.sessions,
        extension_id: BridgeTest::EXTENSION_ID,
        message: BridgeServerMessage::Response(ApiResponse::from((
            "r1",
            serde_json::json!({ "ok": true }),
        ))),
    })
    .unwrap();
    let response: BridgeServerMessage = BridgeTest::read_json(&mut socket);
    assert_eq!(
        response,
        BridgeServerMessage::Response(ApiResponse::from(("r1", serde_json::json!({ "ok": true }))))
    );
}

#[test]
fn inbound_message_wakes_host() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();
    let identity = server
        .identities
        .get(BridgeTest::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(
        &mut socket,
        &BridgeTest::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = BridgeTest::read_json(&mut socket);
    struct CountWake(Arc<AtomicUsize>);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let wakes = Arc::new(AtomicUsize::new(0));
    server
        .inbound_queue
        .arm(Waker::from(Arc::new(CountWake(Arc::clone(&wakes)))));
    let request = ApiRequest {
        request_id: "wake".into(),
        namespace: "tabs".into(),
        method: "query".into(),
        arguments: serde_json::json!({}),
        caller_context: crate::protocol::ExtensionCallerContext::ServiceWorker {
            extension_id: BridgeTest::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };

    BridgeTest::send_json(&mut socket, &BridgeClientMessage::ApiRequest(request));
    let _ = BridgeTest::recv_inbound(&server);

    assert_eq!(wakes.load(Ordering::Acquire), 1);
}

#[test]
fn rejects_wrong_token_and_closes_socket() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();
    let identity = server
        .identities
        .get(BridgeTest::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(&mut socket, &BridgeTest::hello(&identity, "wrong".into()));

    let fatal: BridgeServerMessage = BridgeTest::read_json(&mut socket);
    assert_eq!(
        fatal,
        BridgeServerMessage::Fatal(ExtensionApiError::from((
            "authentication_failed",
            "bridge authentication failed"
        )))
    );
    assert!(matches!(
        socket.read(),
        Ok(Message::Close(_)) | Err(tungstenite::Error::ConnectionClosed)
    ));
}

#[test]
fn rejects_non_extension_websocket_origin() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();

    let error = BridgeTest::connect_with_origin(&server, "https://example.com").unwrap_err();

    assert!(
        matches!(error, tungstenite::Error::Http(response) if response.status() == StatusCode::FORBIDDEN)
    );
}

#[test]
fn rejects_client_selected_context_authority() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();
    let identity = server
        .identities
        .get(BridgeTest::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(
        &mut socket,
        &BridgeClientMessage::Hello(BridgeHello {
            protocol_version: BRIDGE_PROTOCOL_VERSION,
            extension_id: identity.extension_id,
            profile_id: identity.profile_id,
            token: identity.token,
            context_id: "worker".into(),
            context_kind: ExtensionContextKind::ServiceWorker,
        }),
    );

    let fatal: BridgeServerMessage = BridgeTest::read_json(&mut socket);

    assert_eq!(
        fatal,
        BridgeServerMessage::Fatal(ExtensionApiError::from((
            "authentication_failed",
            "bridge authentication failed"
        )))
    );
}

#[test]
fn connection_counter_enforces_limit() {
    let counter = Arc::new(AtomicUsize::new(0));
    let first = CounterGuard::try_from((&counter, 1)).unwrap();

    assert!(CounterGuard::try_from((&counter, 1)).is_err());
    drop(first);
    assert!(CounterGuard::try_from((&counter, 1)).is_ok());
}

#[test]
fn replacement_session_cancels_old_inbound_route() {
    let server = ExtensionBridgeServer::start("personal", [BridgeTest::EXTENSION_ID]).unwrap();
    let identity = server
        .identities
        .get(BridgeTest::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut first = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(
        &mut first,
        &BridgeTest::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = BridgeTest::read_json(&mut first);
    let mut second = BridgeTest::connect_bridge(&server);
    BridgeTest::send_json(
        &mut second,
        &BridgeTest::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = BridgeTest::read_json(&mut second);
    let request = ApiRequest {
        request_id: "replacement".into(),
        namespace: "tabs".into(),
        method: "query".into(),
        arguments: serde_json::json!({}),
        caller_context: crate::protocol::ExtensionCallerContext::ServiceWorker {
            extension_id: BridgeTest::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };

    let _ = first.send(Message::Text(
        serde_json::to_string(&BridgeClientMessage::ApiRequest(request.clone()))
            .unwrap()
            .into(),
    ));
    thread::sleep(Duration::from_millis(20));
    if let Some(stale) = server.inbound_rx.try_recv() {
        assert!(
            !SessionIsCurrent::from((
                &server.sessions,
                stale.extension_id.as_str(),
                stale.session_id
            ))
            .0
        );
    }

    BridgeTest::send_json(
        &mut second,
        &BridgeClientMessage::ApiRequest(request.clone()),
    );
    let inbound = BridgeTest::recv_inbound(&server);
    assert_eq!(inbound.message, BridgeClientMessage::ApiRequest(request));
}

#[test]
fn rejected_handshake_releases_watchdog_socket_immediately() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let (server_stream, _) = listener.accept().unwrap();
    server_stream.set_nonblocking(true).unwrap();
    let identities = HashMap::new();
    let started = Instant::now();
    let server_thread = thread::spawn(move || {
        let runtime = AsyncRuntime::new();
        runtime.block_on(async move {
            let stream = BridgeStream::try_from(server_stream).unwrap();
            let deadline = TokioInstant::now() + Duration::from_secs(5);
            handshake::BridgeHandshake {
                identities: &identities,
                stream,
                deadline,
            }
            .await
            .is_err()
        })
    });
    client
        .write_all(
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: https://example.com\r\n\r\n",
        )
        .unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();

    assert!(server_thread.join().unwrap());
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "watchdog held socket open for {:?}",
        started.elapsed()
    );
}

#[test]
fn stalled_handshake_still_times_out_at_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let _client = TcpStream::connect(addr).unwrap();
    let (server_stream, _) = listener.accept().unwrap();
    server_stream.set_nonblocking(true).unwrap();
    let identities = HashMap::new();
    let started = Instant::now();
    let runtime = AsyncRuntime::new();

    let result = runtime.block_on(async move {
        let stream = BridgeStream::try_from(server_stream).unwrap();
        let deadline = TokioInstant::now() + Duration::from_millis(80);
        handshake::BridgeHandshake {
            identities: &identities,
            stream,
            deadline,
        }
        .await
    });

    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}
