use serde_json::{Value, json};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::PageMetadata;
use vmux_ecs::layout::stack::{CloseStackRequest, Stack};

use crate::host::bridge::BridgeAuthorization;
use crate::host::manager_page::popup;
use crate::host::method::{ExtensionCall, ExtensionResponse};
use crate::host::model::{ExtensionModel, ExtensionModelEvent, ExtensionTabSnapshot};
use crate::platform::{ExtensionPlatform, Host};
use crate::protocol::{ApiRequest, ExtensionCallerContext};

use super::*;

const EXTENSION_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Fixture {
    app: App,
}

impl Fixture {
    fn new(model: ExtensionModel) -> Self {
        let mut app = App::new();
        app.add_plugins((
            crate::host::method::ExtensionMethodRuntimePlugin,
            ExtensionWindowsPlugin,
        ))
        .add_message::<popup::OpenRequest>()
        .add_message::<popup::CloseRequest>()
        .add_message::<vmux_ecs::OpenRequest>()
        .add_message::<CloseStackRequest>()
        .add_message::<ExtensionModelEvent>();
        app.world_mut().spawn(model);
        app.update();
        Self { app }
    }

    fn with_default_model() -> Self {
        Self::new(ExtensionModel {
            windows: vec![ExtensionWindowSnapshot {
                id: 1,
                focused: true,
                left: 10,
                top: 20,
                width: 1200,
                height: 800,
                incognito: false,
                window_type: "normal".into(),
                state: "normal".into(),
                always_on_top: false,
            }],
            tabs: vec![ExtensionTabSnapshot {
                id: 7,
                window_id: 1,
                index: 0,
                active: true,
                highlighted: true,
                pinned: false,
                url: "https://example.com/".into(),
                title: "Example".into(),
                status: "complete".into(),
            }],
        })
    }

    fn request(method: &str, arguments: Value) -> ApiRequest {
        ApiRequest {
            request_id: method.into(),
            namespace: "windows".into(),
            method: method.into(),
            arguments,
            caller_context: ExtensionCallerContext::ServiceWorker {
                extension_id: EXTENSION_ID.into(),
                context_id: "worker".into(),
                url: Some(format!("chrome-extension://{EXTENSION_ID}/background.js")),
            },
        }
    }

    fn dispatch(
        &mut self,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let entity = self
            .app
            .world_mut()
            .spawn(ExtensionCall {
                extension_id: request.caller_context.extension_id().to_string(),
                session_id: 1,
                request: request.clone(),
                authorization: authorization.clone(),
                conformance_enabled: false,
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
        response
    }
}

#[test]
fn creates_queries_updates_and_removes_extension_window() {
    let mut fixture = Fixture::with_default_model();
    let popout_url = format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/fido2");
    let created = fixture
        .dispatch(
            &Fixture::request(
                "create",
                json!([{
                    "url": popout_url,
                    "type": "popup",
                    "width": 900,
                    "height": 700
                }]),
            ),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let id = created["id"].as_i64().unwrap() as i32;
    assert_eq!(created["type"], "popup");
    assert_eq!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<OpenExtensionWindowRequest>>()
            .drain()
            .count(),
        1
    );
    fixture
        .app
        .world_mut()
        .query::<&mut ExtensionModel>()
        .single_mut(fixture.app.world_mut())
        .unwrap()
        .tabs
        .push(ExtensionTabSnapshot {
            id: 8,
            window_id: if Host::supports_native_popups() {
                id
            } else {
                1
            },
            index: 1,
            active: !Host::supports_native_popups(),
            highlighted: true,
            pinned: false,
            url: format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/vault"),
            title: "Bitwarden".into(),
            status: "complete".into(),
        });

    let all = fixture
        .dispatch(
            &Fixture::request("getAll", json!([{ "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(all.as_array().unwrap().len(), 2);
    let virtual_window = all
        .as_array()
        .unwrap()
        .iter()
        .find(|window| window["id"] == id)
        .unwrap();
    assert_eq!(virtual_window["tabs"][0]["windowId"], id);

    let updated = fixture
        .dispatch(
            &Fixture::request("update", json!([id, { "left": 42, "focused": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(updated["left"], 42);

    let mut events_cursor = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>()
        .get_cursor();
    let _ = events_cursor
        .read(
            fixture
                .app
                .world()
                .resource::<Messages<VirtualWindowModelEvent>>(),
        )
        .count();
    fixture
        .dispatch(
            &Fixture::request("remove", json!([id])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let close = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<CloseExtensionWindowRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(close.tab_ids, vec![8]);
    let events = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>();
    assert!(events_cursor.read(events).any(|entry| {
        entry.owner == EXTENSION_ID
            && matches!(
                entry.event,
                ExtensionModelEvent::WindowRemoved { window_id } if window_id == id
            )
    }));
}

#[test]
fn current_window_resolves_extension_page_url() {
    let mut fixture = Fixture::with_default_model();
    let created = fixture
        .dispatch(
            &Fixture::request(
                "create",
                json!([{ "url": format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/fido2") }]),
            ),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let id = created["id"].as_i64().unwrap();
    let mut current = Fixture::request("getCurrent", json!([]));
    current.caller_context = ExtensionCallerContext::ExtensionPage {
        extension_id: EXTENSION_ID.into(),
        context_id: "document".into(),
        url: format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/vault"),
        document_id: "document".into(),
    };

    let result = fixture
        .dispatch(&current, &BridgeAuthorization::default())
        .unwrap();

    assert_eq!(result["id"], id);
}

#[test]
fn get_maps_chromium_native_window_id_to_focused_host_window() {
    let mut fixture = Fixture::with_default_model();

    let result = fixture
        .dispatch(
            &Fixture::request("get", json!([1_798_152_106, { "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();

    assert_eq!(result["id"], 1);
    assert_eq!(result["left"], 10);
    assert_eq!(result["tabs"][0]["id"], 7);
}

#[test]
fn get_maps_window_id_none_to_current_window_with_geometry() {
    let mut fixture = Fixture::with_default_model();

    let result = fixture
        .dispatch(
            &Fixture::request("get", json!([WINDOW_ID_NONE, { "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();

    assert_eq!(result["id"], 1);
    assert_eq!(result["left"], 10);
    assert_eq!(result["top"], 20);
    assert_eq!(result["width"], 1200);
    assert_eq!(result["height"], 800);
    assert_eq!(result["tabs"][0]["id"], 7);
}

#[test]
fn window_queries_return_fallback_geometry_before_host_projection() {
    let mut fixture = Fixture::new(ExtensionModel::default());

    let by_id = fixture
        .dispatch(
            &Fixture::request("get", json!([1_798_152_106, { "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let current = fixture
        .dispatch(
            &Fixture::request("getCurrent", json!([{ "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();

    assert_eq!(by_id["id"], 1_798_152_106);
    assert_eq!(by_id["left"], 0);
    assert_eq!(by_id["top"], 0);
    assert_eq!(by_id["width"], 1920);
    assert_eq!(by_id["height"], 1080);
    assert_eq!(by_id["tabs"], json!([]));
    assert_eq!(current["id"], FALLBACK_HOST_WINDOW_ID);
    assert_eq!(current["width"], 1920);
}

#[test]
fn populated_windows_redact_tab_details_without_permission() {
    let mut fixture = Fixture::with_default_model();
    let result = fixture
        .dispatch(
            &Fixture::request("getAll", json!([{ "populate": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();

    let tab = &result[0]["tabs"][0];
    assert_eq!(tab["id"], 7);
    assert!(tab.get("url").is_none());
    assert!(tab.get("title").is_none());
}

#[test]
fn populated_windows_disclose_tab_details_with_tabs_permission() {
    let mut fixture = Fixture::with_default_model();
    let authorization = BridgeAuthorization {
        permissions: ["tabs".into()].into_iter().collect(),
        ..Default::default()
    };
    let result = fixture
        .dispatch(
            &Fixture::request("getAll", json!([{ "populate": true }])),
            &authorization,
        )
        .unwrap();

    let tab = &result[0]["tabs"][0];
    assert_eq!(tab["url"], "https://example.com/");
    assert_eq!(tab["title"], "Example");
}

#[test]
fn create_rejects_existing_tab_id() {
    let mut fixture = Fixture::with_default_model();
    let error = fixture
        .dispatch(
            &Fixture::request("create", json!([{ "tabId": 7 }])),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();

    assert_eq!(error.code, "unsupported_option");
}

#[test]
fn close_fallback_selects_most_recent_matching_extension_page() {
    let mut fixture = Fixture::new(ExtensionModel::default());
    let older = fixture
        .app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: format!("chrome-extension://{EXTENSION_ID}/popup/index.html#/vault"),
                ..Default::default()
            },
            LastActivatedAt(1),
        ))
        .id();
    let popout = fixture
        .app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: format!("chrome-extension://{EXTENSION_ID}/popup/index.html#/fido2"),
                ..Default::default()
            },
            LastActivatedAt(2),
        ))
        .id();
    let mut cursor = fixture
        .app
        .world()
        .resource::<Messages<CloseStackRequest>>()
        .get_cursor();
    fixture
        .app
        .world_mut()
        .write_message(CloseExtensionWindowRequest {
            window_id: None,
            tab_ids: Vec::new(),
            urls: vec![format!(
                "chrome-extension://{EXTENSION_ID}/popup/index.html?singleActionPopout=fido#/fido2"
            )],
        });

    fixture.app.update();

    let messages = fixture
        .app
        .world()
        .resource::<Messages<CloseStackRequest>>();
    let closed = cursor
        .read(messages)
        .map(|request| request.stack)
        .collect::<Vec<_>>();
    assert_eq!(closed, vec![popout]);
    assert_ne!(closed[0], older);
}

#[test]
fn virtual_window_update_emits_focus_gain_and_single_focus_loss_event() {
    let mut fixture = Fixture::with_default_model();
    let created = fixture
        .dispatch(
            &Fixture::request(
                "create",
                json!([{
                    "url": format!("chrome-extension://{EXTENSION_ID}/popup/index.html"),
                    "type": "popup",
                    "focused": false
                }]),
            ),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let id = created["id"].as_i64().unwrap() as i32;
    assert_eq!(created["focused"], false);

    let mut cursor = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>()
        .get_cursor();
    let _ = cursor
        .read(
            fixture
                .app
                .world()
                .resource::<Messages<VirtualWindowModelEvent>>(),
        )
        .count();

    let focused = fixture
        .dispatch(
            &Fixture::request("update", json!([id, { "focused": true }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(focused["focused"], true);
    let gain_events = cursor
        .read(
            fixture
                .app
                .world()
                .resource::<Messages<VirtualWindowModelEvent>>(),
        )
        .filter(|entry| entry.owner == EXTENSION_ID)
        .map(|entry| entry.event.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        gain_events,
        vec![ExtensionModelEvent::WindowFocusChanged { window_id: id }]
    );

    let blurred = fixture
        .dispatch(
            &Fixture::request("update", json!([id, { "focused": false }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(blurred["focused"], false);
    let loss_events = cursor
        .read(
            fixture
                .app
                .world()
                .resource::<Messages<VirtualWindowModelEvent>>(),
        )
        .filter(|entry| entry.owner == EXTENSION_ID)
        .map(|entry| entry.event.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        loss_events,
        vec![ExtensionModelEvent::WindowFocusChanged { window_id: 1 }]
    );
}

#[test]
fn remove_resolves_window_id_current_for_extension_page() {
    let mut fixture = Fixture::with_default_model();
    let created = fixture
        .dispatch(
            &Fixture::request(
                "create",
                json!([{
                    "url": format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/fido2"),
                    "type": "popup"
                }]),
            ),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let id = created["id"].as_i64().unwrap() as i32;

    let mut events_cursor = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>()
        .get_cursor();
    let _ = events_cursor
        .read(
            fixture
                .app
                .world()
                .resource::<Messages<VirtualWindowModelEvent>>(),
        )
        .count();

    let mut remove_current = Fixture::request("remove", json!([WINDOW_ID_CURRENT]));
    remove_current.caller_context = ExtensionCallerContext::ExtensionPage {
        extension_id: EXTENSION_ID.into(),
        context_id: "document".into(),
        url: format!("chrome-extension://{EXTENSION_ID}/popup/index.html?x=1#/vault"),
        document_id: "document".into(),
    };
    let result = fixture
        .dispatch(&remove_current, &BridgeAuthorization::default())
        .unwrap();
    assert_eq!(result, Value::Null);

    let close = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<CloseExtensionWindowRequest>>()
        .drain()
        .next()
        .unwrap();
    assert_eq!(close.window_id, Some(id));

    let events = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>();
    assert!(events_cursor.read(events).any(|entry| {
        entry.owner == EXTENSION_ID
            && matches!(
                entry.event,
                ExtensionModelEvent::WindowRemoved { window_id } if window_id == id
            )
    }));

    let err = fixture
        .dispatch(
            &Fixture::request("remove", json!([id])),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();
    assert_eq!(err.code, "window_not_found");
}

#[test]
fn update_rejects_non_object_update_info() {
    let mut fixture = Fixture::with_default_model();

    let err = fixture
        .dispatch(
            &Fixture::request("update", json!([1, [300]])),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();
    assert_eq!(err.code, "invalid_arguments");

    let updated = fixture
        .dispatch(
            &Fixture::request("update", json!([1, { "left": 300 }])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(updated["left"], 300);
}

#[test]
fn create_rejects_array_options_and_explicit_null_fields() {
    let mut fixture = Fixture::with_default_model();

    let array_err = fixture
        .dispatch(
            &Fixture::request(
                "create",
                json!([[null, false, null, null, null, null, null, null, null, null]]),
            ),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();
    assert_eq!(array_err.code, "invalid_arguments");

    let null_tab_err = fixture
        .dispatch(
            &Fixture::request("create", json!([{ "tabId": null }])),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();
    assert_eq!(null_tab_err.code, "unsupported_option");

    for key in ["left", "top", "width", "height"] {
        let bounds_err = fixture
            .dispatch(
                &Fixture::request("create", json!([{ "state": "maximized", key: null }])),
                &BridgeAuthorization::default(),
            )
            .unwrap_err();
        assert_eq!(bounds_err.code, "invalid_arguments");
    }

    let null_url_err = fixture
        .dispatch(
            &Fixture::request("create", json!([{ "url": null }])),
            &BridgeAuthorization::default(),
        )
        .unwrap_err();
    assert_eq!(null_url_err.code, "invalid_arguments");

    let omitted = fixture
        .dispatch(
            &Fixture::request("create", json!([])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(omitted["focused"], true);
}

#[test]
fn window_read_options_ignore_non_string_types_and_non_bool_populate() {
    let mut fixture = Fixture::with_default_model();
    let loose = json!({ "populate": null, "windowTypes": ["normal", null, 42] });
    let empty_types = json!({ "windowTypes": [] });

    let get_ok = fixture
        .dispatch(
            &Fixture::request("get", json!([1, loose])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(get_ok["id"], 1);
    assert!(get_ok.get("tabs").is_none());

    for method in ["getCurrent", "getLastFocused"] {
        let ok = fixture
            .dispatch(
                &Fixture::request(method, json!([loose])),
                &BridgeAuthorization::default(),
            )
            .unwrap();
        assert_eq!(ok["id"], 1);
        assert!(ok.get("tabs").is_none());

        let filtered = fixture
            .dispatch(
                &Fixture::request(method, json!([empty_types])),
                &BridgeAuthorization::default(),
            )
            .unwrap_err();
        assert_eq!(filtered.code, "window_not_found");
    }

    let all_ok = fixture
        .dispatch(
            &Fixture::request("getAll", json!([loose])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(all_ok.as_array().unwrap().len(), 1);
    assert!(all_ok[0].get("tabs").is_none());

    let all_empty = fixture
        .dispatch(
            &Fixture::request("getAll", json!([empty_types])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    assert_eq!(all_empty.as_array().unwrap().len(), 0);
}

#[test]
fn multiple_focused_creates_in_one_update_leave_only_last_focused_window_focused() {
    let mut fixture = Fixture::with_default_model();
    let spawn = |app: &mut App, args: Value| {
        app.world_mut()
            .spawn(ExtensionCall {
                extension_id: EXTENSION_ID.into(),
                session_id: 1,
                request: Fixture::request("create", args),
                authorization: BridgeAuthorization::default(),
                conformance_enabled: false,
                send_to_bridge: false,
            })
            .id()
    };
    let first = spawn(&mut fixture.app, json!([{ "focused": true }]));
    let second = spawn(&mut fixture.app, json!([{ "focused": true }]));
    let third = spawn(&mut fixture.app, json!([{ "focused": false }]));

    fixture.app.update();

    let id_of = |entity: Entity| {
        fixture
            .app
            .world()
            .get::<ExtensionResponse>(entity)
            .unwrap()
            .0
            .as_ref()
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let first_id = id_of(first);
    let second_id = id_of(second);
    let third_id = id_of(third);

    let all = fixture
        .dispatch(
            &Fixture::request("getAll", json!([{}])),
            &BridgeAuthorization::default(),
        )
        .unwrap();
    let focused_of = |id: i64| {
        all.as_array()
            .unwrap()
            .iter()
            .find(|window| window["id"] == id)
            .unwrap()["focused"]
            .as_bool()
            .unwrap()
    };
    assert!(!focused_of(first_id));
    assert!(focused_of(second_id));
    assert!(!focused_of(third_id));
}
