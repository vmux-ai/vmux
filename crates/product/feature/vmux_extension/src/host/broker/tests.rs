use std::time::{Duration, Instant};

use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, connect, http::HeaderValue,
    stream::MaybeTlsStream,
};
use vmux_layout::stack::CloseStackRequest;

use crate::host::access::BridgeAuthorizationRevoked;
use crate::host::bridge::{BridgeAuthorization, BridgeRegistration, ExtensionBridgeServer};
use crate::host::manager_page::popup;
use crate::host::method::{ExtensionRequest, ExtensionResponse};
use crate::host::model::{ExtensionModel, ExtensionModelEvent};
use crate::host::tabs::ExtensionTabsPlugin;
use crate::host::windows::ExtensionWindowsPlugin;
use crate::protocol::{
    ApiRequest, ApiResponse, BRIDGE_PROTOCOL_VERSION, BridgeClientMessage, BridgeHello,
    BridgeServerMessage, EventSubscribe, ExtensionApiError, ExtensionCallerContext,
    ExtensionContextKind,
};

use super::policy::AuthorizedRequest;
use super::subscribe::ConformanceWakeScheduler;
use super::targets::TargetCollector;
use super::*;

const EXTENSION_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Fixture {
    app: App,
}

impl Fixture {
    fn new(server: ExtensionBridgeServer, scheduler: Option<ConformanceWakeScheduler>) -> Self {
        let mut app = App::new();
        app.add_plugins((
            crate::host::method::ExtensionMethodRuntimePlugin,
            ExtensionWindowsPlugin,
            ExtensionTabsPlugin,
            ExtensionBrokerPlugin,
        ))
        .add_message::<BridgeAuthorizationRevoked>()
        .add_message::<vmux_layout::stack::OpenRequest>()
        .add_message::<CloseStackRequest>()
        .add_message::<popup::OpenRequest>()
        .add_message::<popup::CloseRequest>()
        .add_message::<ExtensionModelEvent>();
        app.world_mut().spawn(ExtensionModel::default());
        app.update();
        if let Some(scheduler) = scheduler {
            let broker = app
                .world_mut()
                .query_filtered::<Entity, With<SequenceCounter<BridgeOrder>>>()
                .single(app.world())
                .unwrap();
            app.world_mut().entity_mut(broker).insert(scheduler);
        }
        app.world_mut().spawn(server);
        Self { app }
    }

    fn caller_context() -> ExtensionCallerContext {
        ExtensionCallerContext::ServiceWorker {
            extension_id: EXTENSION_ID.into(),
            context_id: "service-worker".into(),
            url: None,
        }
    }

    fn conformance_server() -> ExtensionBridgeServer {
        ExtensionBridgeServer::start_registered(
            "personal",
            [BridgeRegistration {
                extension_id: EXTENSION_ID.into(),
                authorization: BridgeAuthorization {
                    conformance: true,
                    ..Default::default()
                },
            }],
        )
        .unwrap()
    }

    fn server(&mut self) -> &ExtensionBridgeServer {
        self.app
            .world_mut()
            .query::<&ExtensionBridgeServer>()
            .single(self.app.world())
            .unwrap()
    }

    fn connect(server: &ExtensionBridgeServer) -> WebSocket<MaybeTlsStream<std::net::TcpStream>> {
        let identity = server.identities.get(EXTENSION_ID).unwrap().clone();
        let mut request = server.endpoint.as_str().into_client_request().unwrap();
        request.headers_mut().insert(
            "origin",
            HeaderValue::from_str(&format!("chrome-extension://{EXTENSION_ID}")).unwrap(),
        );
        let (mut socket, _) = connect(request).unwrap();
        Self::send(
            &mut socket,
            &BridgeClientMessage::Hello(BridgeHello {
                protocol_version: BRIDGE_PROTOCOL_VERSION,
                extension_id: identity.extension_id,
                profile_id: identity.profile_id,
                token: identity.token,
                context_id: "bridge-page".into(),
                context_kind: ExtensionContextKind::BridgePage,
            }),
        );
        assert!(matches!(
            Self::read(&mut socket),
            BridgeServerMessage::Ready { .. }
        ));
        socket
    }

    fn connect_socket(
        server: &ExtensionBridgeServer,
    ) -> WebSocket<MaybeTlsStream<std::net::TcpStream>> {
        let mut request = server.endpoint.as_str().into_client_request().unwrap();
        request.headers_mut().insert(
            "origin",
            HeaderValue::from_str(&format!("chrome-extension://{EXTENSION_ID}")).unwrap(),
        );
        connect(request).unwrap().0
    }

    fn send(
        socket: &mut WebSocket<MaybeTlsStream<std::net::TcpStream>>,
        message: &BridgeClientMessage,
    ) {
        socket
            .send(Message::Text(
                serde_json::to_string(message).unwrap().into(),
            ))
            .unwrap();
    }

    fn read(socket: &mut WebSocket<MaybeTlsStream<std::net::TcpStream>>) -> BridgeServerMessage {
        match socket.read().unwrap() {
            Message::Text(text) => serde_json::from_str(&text).unwrap(),
            message => panic!("unexpected bridge frame: {message:?}"),
        }
    }

    fn pump(&mut self) {
        for _ in 0..20 {
            self.app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn dispatch_direct(
        &mut self,
        request: ApiRequest,
        authorization: &BridgeAuthorization,
        conformance_enabled: bool,
    ) -> BridgeServerMessage {
        let request_id = request.request_id.clone();
        let entity = self
            .app
            .world_mut()
            .spawn(ExtensionRequest {
                extension_id: request.caller_context.extension_id().to_string(),
                session_id: 1,
                request,
                authorization: authorization.clone(),
                conformance_enabled,
                send_to_bridge: false,
            })
            .id();
        self.app.update();
        let response = self
            .app
            .world()
            .get::<ExtensionResponse>(entity)
            .expect("extension response")
            .0
            .clone();
        self.app.world_mut().entity_mut(entity).despawn();
        match response {
            Ok(result) => BridgeServerMessage::Response(ApiResponse::success(request_id, result)),
            Err(error) => BridgeServerMessage::Response(ApiResponse::failure(request_id, error)),
        }
    }
}

#[test]
fn window_create_dispatches_extension_page_through_app_command() {
    let mut fixture = Fixture::new(Fixture::conformance_server(), None);
    let request = ApiRequest {
        request_id: "window-create".into(),
        namespace: "windows".into(),
        method: "create".into(),
        arguments: serde_json::json!([{
            "url": format!("chrome-extension://{EXTENSION_ID}/popup/index.html")
        }]),
        caller_context: Fixture::caller_context(),
    };

    let response = fixture.dispatch_direct(request, &BridgeAuthorization::default(), false);

    let open = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<crate::host::windows::OpenExtensionWindowRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(open.window_type, "normal");
    assert_eq!(
        open.urls,
        vec![Some(format!(
            "chrome-extension://{EXTENSION_ID}/popup/index.html"
        ))]
    );
    let BridgeServerMessage::Response(response) = response else {
        panic!("expected response");
    };
    assert_eq!(response.request_id, "window-create");
    assert!(response.result.unwrap()["id"].as_i64().is_some());
}

#[test]
fn window_create_rejects_other_extension_origin() {
    let mut fixture = Fixture::new(Fixture::conformance_server(), None);
    let request = ApiRequest {
        request_id: "window-create".into(),
        namespace: "windows".into(),
        method: "create".into(),
        arguments: serde_json::json!([{
            "url": "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/popup.html"
        }]),
        caller_context: Fixture::caller_context(),
    };

    let response = fixture.dispatch_direct(request, &BridgeAuthorization::default(), false);

    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<vmux_layout::stack::OpenRequest>>()
            .is_empty()
    );
    assert_eq!(
        response,
        BridgeServerMessage::Response(ApiResponse::failure(
            "window-create",
            ExtensionApiError::new("invalid_url", "window URL uses an unsupported scheme"),
        ))
    );
}

#[test]
fn tabs_create_resolves_relative_extension_url_without_spawning_virtual_window() {
    let mut fixture = Fixture::new(Fixture::conformance_server(), None);
    let request = ApiRequest {
        request_id: "tab-create-relative".into(),
        namespace: "tabs".into(),
        method: "create".into(),
        arguments: serde_json::json!([{ "url": "popup/options.html?tab=1#sec" }]),
        caller_context: Fixture::caller_context(),
    };

    let response = fixture.dispatch_direct(request, &BridgeAuthorization::default(), false);

    assert_eq!(
        response,
        BridgeServerMessage::Response(ApiResponse::success(
            "tab-create-relative",
            serde_json::Value::Null
        ))
    );
    let open = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<vmux_layout::stack::OpenRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(
        open.url.as_deref(),
        Some(format!("chrome-extension://{EXTENSION_ID}/popup/options.html?tab=1#sec").as_str())
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<crate::host::windows::OpenExtensionWindowRequest>>()
            .is_empty()
    );
}

#[test]
fn tabs_create_rejects_protocol_relative_and_foreign_extension_urls() {
    let mut fixture = Fixture::new(Fixture::conformance_server(), None);
    for url in [
        "//evil.example/phish",
        "javascript:alert(1)",
        "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/popup.html",
    ] {
        let request = ApiRequest {
            request_id: format!("tab-create-{url}"),
            namespace: "tabs".into(),
            method: "create".into(),
            arguments: serde_json::json!([{ "url": url }]),
            caller_context: Fixture::caller_context(),
        };

        let response = fixture.dispatch_direct(request, &BridgeAuthorization::default(), false);

        assert_eq!(
            response,
            BridgeServerMessage::Response(ApiResponse::failure(
                format!("tab-create-{url}"),
                ExtensionApiError::new(
                    "invalid_url",
                    "extension page URL uses an unsupported scheme"
                ),
            ))
        );
    }
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<vmux_layout::stack::OpenRequest>>()
            .is_empty()
    );
}

#[test]
fn rejects_untested_api_request() {
    let server = Fixture::conformance_server();
    let identity = server.identities.get(EXTENSION_ID).unwrap().clone();
    let mut socket = Fixture::connect_socket(&server);
    Fixture::send(
        &mut socket,
        &BridgeClientMessage::Hello(BridgeHello {
            protocol_version: BRIDGE_PROTOCOL_VERSION,
            extension_id: identity.extension_id,
            profile_id: identity.profile_id,
            token: identity.token,
            context_id: "bridge-page".into(),
            context_kind: ExtensionContextKind::BridgePage,
        }),
    );
    assert!(matches!(
        Fixture::read(&mut socket),
        BridgeServerMessage::Ready { .. }
    ));
    Fixture::send(
        &mut socket,
        &BridgeClientMessage::ApiRequest(ApiRequest {
            request_id: "r1".into(),
            namespace: "runtime".into(),
            method: "sendMessage".into(),
            arguments: serde_json::json!({}),
            caller_context: Fixture::caller_context(),
        }),
    );

    let mut fixture = Fixture::new(server, None);
    fixture.pump();

    let response = Fixture::read(&mut socket);
    assert_eq!(
        response,
        BridgeServerMessage::Response(ApiResponse::failure(
            "r1",
            ExtensionApiError::new(
                "unsupported_api",
                format!(
                    "runtime.sendMessage is Untested for Chromium 148 on {}",
                    ExtensionEnvironment::PLATFORM
                )
            )
        ))
    );

    socket.close(None).unwrap();
    drop(socket);
    std::thread::sleep(Duration::from_millis(50));
    let mut restarted = Fixture::connect(fixture.server());
    Fixture::send(
        &mut restarted,
        &BridgeClientMessage::ApiRequest(ApiRequest {
            request_id: "r1".into(),
            namespace: "tabs".into(),
            method: "query".into(),
            arguments: serde_json::json!({}),
            caller_context: Fixture::caller_context(),
        }),
    );
    fixture.pump();

    assert_eq!(Fixture::read(&mut restarted), response);
    let cached_count = fixture
        .app
        .world_mut()
        .query::<(&crate::Id, &CachedBridgeResponse)>()
        .iter(fixture.app.world())
        .filter(|(id, _)| id.0 == EXTENSION_ID)
        .count();
    assert_eq!(cached_count, 1);
}

#[test]
fn conformance_snapshot_requires_gate() {
    let mut fixture = Fixture::new(Fixture::conformance_server(), None);
    let model = ExtensionModel::default();
    let request = || ApiRequest {
        request_id: "snapshot".into(),
        namespace: CONFORMANCE_NAMESPACE.into(),
        method: "snapshot".into(),
        arguments: serde_json::json!({}),
        caller_context: Fixture::caller_context(),
    };

    let enabled = fixture.dispatch_direct(request(), &BridgeAuthorization::default(), true);
    assert_eq!(
        enabled,
        BridgeServerMessage::Response(ApiResponse::success(
            "snapshot",
            serde_json::to_value(&model).unwrap()
        ))
    );
    let disabled = fixture.dispatch_direct(request(), &BridgeAuthorization::default(), false);
    assert_eq!(
        disabled,
        BridgeServerMessage::Response(ApiResponse::failure(
            "snapshot",
            ExtensionApiError::new("unsupported_api", "reserved conformance API is disabled")
        ))
    );
}

#[test]
fn broker_enforces_api_and_host_permissions() {
    let server = ExtensionBridgeServer::start_registered(
        "personal",
        [BridgeRegistration {
            extension_id: EXTENSION_ID.into(),
            authorization: BridgeAuthorization {
                permissions: ["storage".into(), "scripting".into()].into_iter().collect(),
                host_permissions: vec![
                    crate::match_pattern::ExtensionMatchPattern::parse("https://*.example.com/*")
                        .unwrap(),
                ],
                conformance: false,
            },
        }],
    )
    .unwrap();
    let model = ExtensionModel::default();
    let request = |namespace: &str, method: &str, arguments: serde_json::Value| ApiRequest {
        request_id: "request".into(),
        namespace: namespace.into(),
        method: method.into(),
        arguments,
        caller_context: Fixture::caller_context(),
    };

    assert!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &request("storage.local", "get", serde_json::json!({})),
            false,
        ))
        .is_ok()
    );
    assert_eq!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &request("history", "search", serde_json::json!({})),
            false,
        ))
        .err()
        .unwrap()
        .code,
        "permission_denied"
    );
    assert!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &request(
                "scripting",
                "executeScript",
                serde_json::json!({ "url": "https://login.example.com/form" })
            ),
            false,
        ))
        .is_ok()
    );
    assert_eq!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &request(
                "scripting",
                "executeScript",
                serde_json::json!({ "url": "https://example.org/form" })
            ),
            false,
        ))
        .err()
        .unwrap()
        .code,
        "host_permission_denied"
    );
    assert_eq!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &request(
                "scripting",
                "executeScript",
                serde_json::json!({ "target": { "tabId": 42 } })
            ),
            false,
        ))
        .err()
        .unwrap()
        .code,
        "host_permission_denied"
    );
    let mut invalid_caller = request("storage.local", "get", serde_json::json!({}));
    invalid_caller.caller_context = ExtensionCallerContext::ContentScript {
        extension_id: EXTENSION_ID.into(),
        context_id: "document".into(),
        url: "https://login.example.com/form".into(),
        tab_id: 42,
        frame_id: 0,
        document_id: Some("document".into()),
    };
    assert_eq!(
        AuthorizedRequest::try_from((
            &model,
            server.authorizations.get(EXTENSION_ID),
            EXTENSION_ID,
            &invalid_caller,
            false,
        ))
        .err()
        .unwrap()
        .code,
        "invalid_context"
    );
}

#[test]
fn subscription_resends_pending_event_until_acknowledged() {
    let server = Fixture::conformance_server();
    let mut socket = Fixture::connect(&server);
    let mut fixture = Fixture::new(server, Some(ConformanceWakeScheduler::default()));
    let first_event = ApiEvent {
        sequence: 1,
        namespace: CONFORMANCE_NAMESPACE.into(),
        event: MODEL_CHANGED_EVENT.into(),
        arguments: serde_json::json!([{ "change": 1 }]),
    };
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        PendingBridgeEvent {
            sequence: first_event.sequence,
            namespace: first_event.namespace.clone(),
            event: first_event.event.clone(),
            arguments: first_event.arguments.clone(),
        },
    ));
    fixture
        .server()
        .sessions
        .send(
            EXTENSION_ID,
            BridgeServerMessage::Event(first_event.clone()),
        )
        .unwrap();
    assert_eq!(
        Fixture::read(&mut socket),
        BridgeServerMessage::Event(first_event.clone())
    );
    socket.close(None).unwrap();
    drop(socket);
    std::thread::sleep(Duration::from_millis(50));

    let mut restarted = Fixture::connect(fixture.server());
    Fixture::send(
        &mut restarted,
        &BridgeClientMessage::Subscribe(EventSubscribe {
            subscription_id: "model".into(),
            namespace: CONFORMANCE_NAMESPACE.into(),
            event: MODEL_CHANGED_EVENT.into(),
            caller_context: Fixture::caller_context(),
        }),
    );
    fixture.pump();

    let resent = Fixture::read(&mut restarted);
    assert_eq!(resent, BridgeServerMessage::Event(first_event.clone()));
    Fixture::send(
        &mut restarted,
        &BridgeClientMessage::Ack {
            sequence: first_event.sequence,
        },
    );
    fixture.pump();
    let pending_count = fixture
        .app
        .world_mut()
        .query::<(&crate::Id, &PendingBridgeEvent)>()
        .iter(fixture.app.world())
        .filter(|(id, _)| id.0 == EXTENSION_ID)
        .count();
    assert_eq!(pending_count, 0);

    Fixture::send(
        &mut restarted,
        &BridgeClientMessage::Ack {
            sequence: first_event.sequence,
        },
    );
    fixture.pump();
    Fixture::send(
        &mut restarted,
        &BridgeClientMessage::ApiRequest(ApiRequest {
            request_id: "after-duplicate-ack".into(),
            namespace: "windows".into(),
            method: "getAll".into(),
            arguments: serde_json::json!([{}]),
            caller_context: Fixture::caller_context(),
        }),
    );
    fixture.pump();
    assert!(matches!(
        Fixture::read(&mut restarted),
        BridgeServerMessage::Response(ApiResponse { request_id, .. })
            if request_id == "after-duplicate-ack"
    ));
}

#[test]
fn windows_subscription_receives_window_events() {
    let server = Fixture::conformance_server();
    let mut socket = Fixture::connect(&server);
    Fixture::send(
        &mut socket,
        &BridgeClientMessage::Subscribe(EventSubscribe {
            subscription_id: "windows.onRemoved".into(),
            namespace: "windows".into(),
            event: "onRemoved".into(),
            caller_context: Fixture::caller_context(),
        }),
    );
    let mut fixture = Fixture::new(server, None);
    fixture.pump();
    assert!(
        fixture
            .app
            .world_mut()
            .query::<(&crate::Id, &BridgeSubscription)>()
            .iter(fixture.app.world())
            .any(|(id, entry)| {
                id.0 == EXTENSION_ID && entry.namespace == "windows" && entry.event == "onRemoved"
            })
    );

    fixture
        .app
        .world_mut()
        .write_message(ExtensionModelEvent::WindowRemoved { window_id: 42 });
    fixture.app.update();

    let BridgeServerMessage::Event(event) = Fixture::read(&mut socket) else {
        panic!("expected window event");
    };
    assert_eq!(event.namespace, "windows");
    assert_eq!(event.event, "onRemoved");
    assert_eq!(event.arguments, serde_json::json!([42]));
}

#[test]
fn duplicate_subscription_schedules_one_wake() {
    let server = Fixture::conformance_server();
    let mut socket = Fixture::connect(&server);
    let subscribe = || {
        BridgeClientMessage::Subscribe(EventSubscribe {
            subscription_id: "model".into(),
            namespace: CONFORMANCE_NAMESPACE.into(),
            event: MODEL_CHANGED_EVENT.into(),
            caller_context: Fixture::caller_context(),
        })
    };
    Fixture::send(&mut socket, &subscribe());
    let (scheduler, scheduled) = crossbeam_channel::unbounded();
    let mut fixture = Fixture::new(
        server,
        Some(ConformanceWakeScheduler {
            delay: Duration::from_secs(35),
            scheduler: Some(scheduler),
            worker: None,
        }),
    );
    fixture.pump();
    let first_deadline = fixture
        .app
        .world_mut()
        .query::<(&crate::Id, &ConformanceWake)>()
        .iter(fixture.app.world())
        .find_map(|(id, wake)| (id.0 == EXTENSION_ID).then_some(wake.deadline.unwrap()))
        .unwrap();
    assert_eq!(scheduled.try_recv().unwrap(), first_deadline);

    Fixture::send(&mut socket, &subscribe());
    fixture.pump();

    let wakes = fixture
        .app
        .world_mut()
        .query::<(&crate::Id, &ConformanceWake)>()
        .iter(fixture.app.world())
        .filter(|(id, _)| id.0 == EXTENSION_ID)
        .map(|(_, wake)| wake.deadline)
        .collect::<Vec<_>>();
    assert_eq!(wakes, vec![Some(first_deadline)]);
    assert_eq!(
        scheduled.try_recv(),
        Err(crossbeam_channel::TryRecvError::Empty)
    );
}

#[test]
fn wake_timer_delivers_snapshot_event() {
    let server = Fixture::conformance_server();
    let mut socket = Fixture::connect(&server);
    let model = ExtensionModel::default();
    let mut fixture = Fixture::new(
        server,
        Some(ConformanceWakeScheduler {
            delay: Duration::ZERO,
            scheduler: None,
            worker: None,
        }),
    );
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        ConformanceWake {
            deadline: Some(Instant::now()),
        },
    ));

    fixture.app.update();

    let BridgeServerMessage::Event(event) = Fixture::read(&mut socket) else {
        panic!("expected wake timer event");
    };
    assert_eq!(event.namespace, CONFORMANCE_NAMESPACE);
    assert_eq!(event.event, MODEL_CHANGED_EVENT);
    assert_eq!(event.arguments, serde_json::json!([model]));
}

#[test]
fn authorization_revocation_despawns_broker_entities_for_extension() {
    let mut fixture = Fixture::new(
        Fixture::conformance_server(),
        Some(ConformanceWakeScheduler::default()),
    );
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        BridgeSubscription {
            context_id: "worker".into(),
            subscription_id: "sub".into(),
            namespace: "windows".into(),
            event: "onRemoved".into(),
        },
    ));
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        PendingBridgeEvent {
            sequence: 1,
            namespace: "windows".into(),
            event: "onRemoved".into(),
            arguments: serde_json::json!([1]),
        },
    ));
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        CachedBridgeResponse {
            request_id: "r1".into(),
            frame_json: serde_json::to_string(&BridgeServerMessage::Heartbeat).unwrap(),
            order: 1,
        },
    ));
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        SeenBridgeRequest {
            session_id: 1,
            request_id: "r1".into(),
            order: 1,
        },
    ));
    fixture.app.world_mut().spawn((
        crate::Id(EXTENSION_ID.into()),
        ConformanceWake {
            deadline: Some(Instant::now() + Duration::from_secs(60)),
        },
    ));

    fixture
        .app
        .world_mut()
        .write_message(BridgeAuthorizationRevoked(EXTENSION_ID.into()));
    fixture.app.update();

    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&BridgeSubscription>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&PendingBridgeEvent>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&CachedBridgeResponse>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&SeenBridgeRequest>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&ConformanceWake>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn host_permissions_reject_mv2_decoy_tab_id_and_unparseable_or_disallowed_urls() {
    let mut model = ExtensionModel::default();
    model.tabs.push(crate::host::model::ExtensionTabSnapshot {
        id: 1,
        window_id: 1,
        index: 0,
        active: false,
        highlighted: false,
        pinned: false,
        title: "Allowed".into(),
        url: "https://allowed.example/page".into(),
        status: "complete".into(),
    });
    model.tabs.push(crate::host::model::ExtensionTabSnapshot {
        id: 2,
        window_id: 1,
        index: 1,
        active: true,
        highlighted: true,
        pinned: false,
        title: "Secret".into(),
        url: "https://secret.example/admin".into(),
        status: "complete".into(),
    });
    model.tabs.push(crate::host::model::ExtensionTabSnapshot {
        id: 3,
        window_id: 1,
        index: 2,
        active: false,
        highlighted: false,
        pinned: false,
        title: "Loading".into(),
        url: String::new(),
        status: "loading".into(),
    });

    let mv2_decoy = ApiRequest {
        request_id: "mv2".into(),
        namespace: "tabs".into(),
        method: "executeScript".into(),
        arguments: serde_json::json!([null, { "code": "1", "tabId": 1 }]),
        caller_context: Fixture::caller_context(),
    };
    let mv2_urls = TargetCollector::try_from((&model, &mv2_decoy))
        .unwrap()
        .urls;
    assert!(
        mv2_urls
            .iter()
            .any(|url| url.as_str() == "https://secret.example/admin")
    );

    let unparseable_tab = ApiRequest {
        request_id: "empty-url".into(),
        namespace: "scripting".into(),
        method: "executeScript".into(),
        arguments: serde_json::json!([{ "target": { "tabId": 3 }, "url": "https://allowed.example/" }]),
        caller_context: Fixture::caller_context(),
    };
    assert_eq!(
        TargetCollector::try_from((&model, &unparseable_tab))
            .err()
            .unwrap()
            .code,
        "host_permission_denied"
    );

    let chrome_scheme = ApiRequest {
        request_id: "chrome-url".into(),
        namespace: "cookies".into(),
        method: "get".into(),
        arguments: serde_json::json!([{ "url": "chrome://settings", "originUrl": "https://allowed.example/" }]),
        caller_context: Fixture::caller_context(),
    };
    assert_eq!(
        TargetCollector::try_from((&model, &chrome_scheme))
            .err()
            .unwrap()
            .code,
        "host_permission_denied"
    );
}
