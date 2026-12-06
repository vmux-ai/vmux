use std::time::{Duration, Instant};

use tungstenite::http::StatusCode;
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, connect, http::HeaderValue,
    stream::MaybeTlsStream,
};

use crate::protocol::{
    ApiRequest, ApiResponse, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage, BridgeHello,
    BridgeServerMessage, ExtensionApiError, ExtensionContextKind,
};

use super::*;

impl ExtensionBridgeServer {
    const EXTENSION_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn connect_bridge(
        server: &ExtensionBridgeServer,
    ) -> WebSocket<MaybeTlsStream<std::net::TcpStream>> {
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
    ) -> tungstenite::Result<(
        WebSocket<MaybeTlsStream<std::net::TcpStream>>,
        tungstenite::handshake::client::Response,
    )> {
        let mut request = server.endpoint().into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", HeaderValue::from_str(origin).unwrap());
        connect(request)
    }

    fn send_json(
        socket: &mut WebSocket<MaybeTlsStream<std::net::TcpStream>>,
        message: &impl serde::Serialize,
    ) {
        socket
            .send(Message::Text(
                serde_json::to_string(message).unwrap().into(),
            ))
            .unwrap();
    }

    fn read_json<T: serde::de::DeserializeOwned>(
        socket: &mut WebSocket<MaybeTlsStream<std::net::TcpStream>>,
    ) -> T {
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
            if let Ok(inbound) = server.try_recv() {
                return inbound;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for bridge frame"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn authenticates_and_routes_bidirectionally() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();
    let identity = server
        .identity(ExtensionBridgeServer::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
        &mut socket,
        &ExtensionBridgeServer::hello(&identity, identity.token.clone()),
    );

    let ready: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut socket);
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
            extension_id: ExtensionBridgeServer::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };
    ExtensionBridgeServer::send_json(
        &mut socket,
        &BridgeClientMessage::ApiRequest(request.clone()),
    );
    let inbound = ExtensionBridgeServer::recv_inbound(&server);
    assert_eq!(inbound.extension_id, ExtensionBridgeServer::EXTENSION_ID);
    assert_eq!(inbound.message, BridgeClientMessage::ApiRequest(request));
    server
        .send(
            ExtensionBridgeServer::EXTENSION_ID,
            BridgeServerMessage::Response(ApiResponse::success(
                "r1",
                serde_json::json!({ "ok": true }),
            )),
        )
        .unwrap();
    let response: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut socket);
    assert_eq!(
        response,
        BridgeServerMessage::Response(ApiResponse::success(
            "r1",
            serde_json::json!({ "ok": true })
        ))
    );
}

#[test]
fn inbound_message_wakes_host() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();
    let identity = server
        .identity(ExtensionBridgeServer::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
        &mut socket,
        &ExtensionBridgeServer::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut socket);
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wakes);
    server.inbound_queue.arm(BridgeWake(Arc::new(move || {
        wake_counter.fetch_add(1, Ordering::AcqRel);
    })));
    let request = ApiRequest {
        request_id: "wake".into(),
        namespace: "tabs".into(),
        method: "query".into(),
        arguments: serde_json::json!({}),
        caller_context: crate::protocol::ExtensionCallerContext::ServiceWorker {
            extension_id: ExtensionBridgeServer::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };

    ExtensionBridgeServer::send_json(&mut socket, &BridgeClientMessage::ApiRequest(request));
    let _ = ExtensionBridgeServer::recv_inbound(&server);

    assert_eq!(wakes.load(Ordering::Acquire), 1);
}

#[test]
fn rejects_wrong_token_and_closes_socket() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();
    let identity = server
        .identity(ExtensionBridgeServer::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
        &mut socket,
        &ExtensionBridgeServer::hello(&identity, "wrong".into()),
    );

    let fatal: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut socket);
    assert_eq!(
        fatal,
        BridgeServerMessage::Fatal(ExtensionApiError::new(
            "authentication_failed",
            "bridge authentication failed"
        ))
    );
    assert!(matches!(
        socket.read(),
        Ok(Message::Close(_)) | Err(tungstenite::Error::ConnectionClosed)
    ));
}

#[test]
fn rejects_non_extension_websocket_origin() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();

    let error =
        ExtensionBridgeServer::connect_with_origin(&server, "https://example.com").unwrap_err();

    assert!(
        matches!(error, tungstenite::Error::Http(response) if response.status() == StatusCode::FORBIDDEN)
    );
}

#[test]
fn rejects_client_selected_context_authority() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();
    let identity = server
        .identity(ExtensionBridgeServer::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut socket = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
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

    let fatal: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut socket);

    assert_eq!(
        fatal,
        BridgeServerMessage::Fatal(ExtensionApiError::new(
            "authentication_failed",
            "bridge authentication failed"
        ))
    );
}

#[test]
fn connection_counter_enforces_limit() {
    let counter = Arc::new(AtomicUsize::new(0));
    let first = ExtensionBridgeServer::try_acquire(&counter, 1).unwrap();

    assert!(ExtensionBridgeServer::try_acquire(&counter, 1).is_none());
    drop(first);
    assert!(ExtensionBridgeServer::try_acquire(&counter, 1).is_some());
}

#[test]
fn replacement_session_cancels_old_inbound_route() {
    let server =
        ExtensionBridgeServer::start("personal", [ExtensionBridgeServer::EXTENSION_ID]).unwrap();
    let identity = server
        .identity(ExtensionBridgeServer::EXTENSION_ID)
        .unwrap()
        .clone();
    let mut first = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
        &mut first,
        &ExtensionBridgeServer::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut first);
    let mut second = ExtensionBridgeServer::connect_bridge(&server);
    ExtensionBridgeServer::send_json(
        &mut second,
        &ExtensionBridgeServer::hello(&identity, identity.token.clone()),
    );
    let _: BridgeServerMessage = ExtensionBridgeServer::read_json(&mut second);
    let request = ApiRequest {
        request_id: "replacement".into(),
        namespace: "tabs".into(),
        method: "query".into(),
        arguments: serde_json::json!({}),
        caller_context: crate::protocol::ExtensionCallerContext::ServiceWorker {
            extension_id: ExtensionBridgeServer::EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        },
    };

    let _ = first.send(Message::Text(
        serde_json::to_string(&BridgeClientMessage::ApiRequest(request.clone()))
            .unwrap()
            .into(),
    ));
    std::thread::sleep(Duration::from_millis(20));
    if let Ok(stale) = server.try_recv() {
        assert!(!server.is_current_session(&stale.extension_id, stale.session_id));
    }

    ExtensionBridgeServer::send_json(
        &mut second,
        &BridgeClientMessage::ApiRequest(request.clone()),
    );
    let inbound = ExtensionBridgeServer::recv_inbound(&server);
    assert_eq!(inbound.message, BridgeClientMessage::ApiRequest(request));
}

#[test]
fn rejected_handshake_releases_watchdog_socket_immediately() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let (server_stream, _) = listener.accept().unwrap();
    let identities = HashMap::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let started = Instant::now();
    let server_thread = std::thread::spawn(move || {
        ExtensionBridgeServer::accept_websocket(server_stream, &identities, deadline).is_err()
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
    use std::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let _client = TcpStream::connect(addr).unwrap();
    let (server_stream, _) = listener.accept().unwrap();
    let identities = HashMap::new();
    let started = Instant::now();
    let deadline = started + Duration::from_millis(80);

    let result = ExtensionBridgeServer::accept_websocket(server_stream, &identities, deadline);

    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}
