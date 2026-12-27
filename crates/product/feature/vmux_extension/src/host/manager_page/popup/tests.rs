use bevy_window::WindowResized;
use serde_json::{Value, json};
use vmux_cef::prelude::Receive;
use vmux_cef::prelude::{IpcEventRawChannel, RequestNavigate};
use vmux_contract::browser::{
    PopupHideRequest, PopupScriptRequest, PopupWebview, WebviewLoadCompleted,
};
use vmux_ecs::UiEvent;
use vmux_ecs::time::TimePlugin;

use crate::host::bridge::BridgeAuthorization;
use crate::host::method::{ExtensionCall, ExtensionResponse};
use crate::host::model::{
    ExtensionModelEvent, ExtensionTabSnapshot, ExtensionWindowSnapshot, VirtualWindowModelEvent,
};
use crate::host::windows::ExtensionWindowsPlugin;
use crate::protocol::{ApiRequest, ExtensionCallerContext};

use super::*;
use vmux_ecs::layout::stack::{CloseStackRequest, Stack};

const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Resource, Default)]
struct Navigations(Vec<(Entity, String)>);

fn navigate(request: On<RequestNavigate>, mut navigations: ResMut<Navigations>) {
    navigations.0.push((request.webview, request.url.clone()));
}

fn observe_popup_hide(_request: On<PopupHideRequest>) {}

fn observe_popup_script(_request: On<PopupScriptRequest>) {}

struct Fixture {
    app: App,
    layout: Entity,
    stack: Entity,
    window: Entity,
}

impl Fixture {
    fn new(popup: Option<&str>) -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            vmux_ecs::OperationPlugin,
            crate::CorePlugin,
        ))
        .add_message::<WindowResized>()
        .add_message::<WebviewLoadCompleted>()
        .add_message::<ExtensionModelEvent>()
        .add_message::<vmux_ecs::OpenRequest>()
        .add_message::<CloseStackRequest>()
        .insert_non_send(Browsers::default())
        .init_resource::<IpcEventRawChannel>()
        .init_resource::<Navigations>()
        .add_observer(navigate)
        .add_observer(observe_popup_hide)
        .add_observer(observe_popup_script)
        .add_plugins((
            crate::host::method::ExtensionMethodRuntimePlugin,
            ExtensionWindowsPlugin,
            PopupPlugin,
        ));
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: (1280, 800).into(),
                    ..Default::default()
                },
                ExtensionWindowId(1),
            ))
            .id();
        let layout = app.world_mut().spawn((LayoutCef, HostWindow(window))).id();
        let stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                vmux_ecs::PageMetadata {
                    url: "https://accounts.google.com/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().spawn(ExtensionModel {
            windows: vec![ExtensionWindowSnapshot {
                id: 1,
                focused: true,
                left: 0,
                top: 0,
                width: 1280,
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
                url: "https://accounts.google.com/".into(),
                title: "Google".into(),
                status: "complete".into(),
            }],
        });
        let mut index = crate::snapshot::Index::default();
        let mut entry = crate::snapshot::ExtEntry {
            id: ID.into(),
            name: "Extension".into(),
            version: "1".into(),
            popup: popup.map(str::to_string),
            ..Default::default()
        };
        entry.profile_enabled.insert("personal".into(), true);
        entry.profile_pinned.insert("personal".into(), true);
        index.entries.push(entry);
        app.world_mut().spawn((
            crate::host::Binding,
            crate::Root("/popup-fixture/extensions".into()),
            crate::ProfileId("personal".into()),
            crate::Seed(Ok(index)),
        ));
        app.update();
        Self {
            app,
            layout,
            stack,
            window,
        }
    }

    fn spawn_request(&mut self, method: &str, arguments: Value) -> Entity {
        self.app
            .world_mut()
            .spawn(ExtensionCall {
                extension_id: ID.into(),
                session_id: 1,
                request: ApiRequest {
                    request_id: "request".into(),
                    namespace: "windows".into(),
                    method: method.into(),
                    arguments,
                    caller_context: ExtensionCallerContext::ServiceWorker {
                        extension_id: ID.into(),
                        context_id: "worker".into(),
                        url: None,
                    },
                },
                authorization: BridgeAuthorization {
                    permissions: ["tabs".to_string()].into(),
                    ..Default::default()
                },
                conformance_enabled: false,
                send_to_bridge: false,
            })
            .id()
    }

    fn take_response(&mut self, entity: Entity) -> Value {
        let result = self
            .app
            .world()
            .get::<ExtensionResponse>(entity)
            .expect("extension response")
            .0
            .clone()
            .unwrap();
        self.app.world_mut().entity_mut(entity).despawn();
        result
    }

    fn dispatch(&mut self, method: &str, arguments: Value) -> Value {
        let entity = self.spawn_request(method, arguments);
        self.app.update();
        self.take_response(entity)
    }

    fn open(&mut self, url: &str) -> i32 {
        let result = self.dispatch("create", json!([{ "type": "popup", "url": url }]));
        result["id"].as_i64().unwrap() as i32
    }

    fn popup(&mut self) -> Entity {
        self.app
            .world_mut()
            .query_filtered::<Entity, With<ExtensionPopup>>()
            .single(self.app.world())
            .unwrap()
    }

    fn reopen(&mut self) {
        self.app.world_mut().trigger(UiEvent {
            page: self.layout,
            payload: ExtensionPopupOpenRequest {
                id: ID.into(),
                anchor: ExtensionPopupAnchor {
                    right: 1200,
                    bottom: 40,
                },
            },
        });
        self.app.update();
    }
}

#[test]
fn authentication_opens_in_the_modal_without_replacing_the_browser_stack() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let url = format!("chrome-extension://{ID}/popup/index.html?singleActionPopout=fido#/fido2");
    let id = fixture.open(&url);
    let popup = fixture.popup();
    assert_eq!(
        fixture.app.world().get::<HostWindow>(popup).unwrap().0,
        fixture.window
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ExtensionWindowId>(popup)
            .unwrap()
            .0,
        id
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(popup)
            .unwrap()
            .url,
        url
    );
    assert!(fixture.app.world().get::<Stack>(popup).is_none());
    assert!(fixture.app.world().get::<Stack>(fixture.stack).is_some());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<vmux_ecs::OpenRequest>>()
            .is_empty()
    );
}

#[test]
fn toolbar_reopening_preserves_the_authentication_document_and_window_identity() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let url = format!("chrome-extension://{ID}/popup/index.html?singleActionPopout=fido#/fido2");
    let id = fixture.open(&url);
    let popup = fixture.popup();
    let url = format!("chrome-extension://{ID}/authentication/confirm.html?challenge=active");
    fixture
        .app
        .world_mut()
        .get_mut::<vmux_ecs::PageMetadata>(popup)
        .unwrap()
        .url = url.clone();
    fixture.reopen();
    assert_eq!(fixture.popup(), popup);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ExtensionWindowId>(popup)
            .unwrap()
            .0,
        id
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(popup)
            .unwrap()
            .url,
        url
    );
    assert!(fixture.app.world().resource::<Navigations>().0.is_empty());
    assert_eq!(
        fixture
            .dispatch("getAll", json!([{}]))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn modal_keeps_the_browser_window_available_for_current_tab_queries() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    fixture.open(&format!("chrome-extension://{ID}/popup/index.html#/unlock"));
    let world = fixture.app.world_mut();
    let mut query = world.query::<&mut ExtensionModel>();
    query.single_mut(world).unwrap().windows[0].focused = false;
    let all = fixture.dispatch("getAll", json!([{ "populate": true }]));
    let browser = all
        .as_array()
        .unwrap()
        .iter()
        .find(|window| window["type"] == "normal")
        .unwrap();
    assert_eq!(browser["focused"], true);
    assert_eq!(browser["tabs"][0]["url"], "https://accounts.google.com/");
}

#[test]
fn extension_without_a_toolbar_document_can_open_an_authentication_modal() {
    let mut fixture = Fixture::new(None);
    fixture.open(&format!(
        "chrome-extension://{ID}/authentication.html#/unlock"
    ));
    let popup = fixture.popup();
    assert!(fixture.app.world().get::<PopupWebview>(popup).is_some());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<vmux_ecs::OpenRequest>>()
            .is_empty()
    );
}

#[test]
fn native_escape_dismisses_the_modal_and_its_virtual_window() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let id = fixture.open(&format!("chrome-extension://{ID}/popup/index.html#/unlock"));
    let popup = fixture.popup();
    fixture.app.world_mut().trigger(Receive {
        webview: popup,
        payload: DismissRequest {
            channel: "vmux-extension-popup-close".into(),
            window_id: id,
        },
    });
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_err());
    assert!(fixture.app.world().get::<Stack>(fixture.stack).is_some());
    assert_eq!(
        fixture
            .dispatch("getAll", json!([{}]))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn toolbar_popup_publishes_its_window_lifecycle() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let mut cursor = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>()
        .get_cursor();
    fixture.reopen();
    let popup = fixture.popup();
    let id = fixture
        .app
        .world()
        .get::<ExtensionWindowId>(popup)
        .unwrap()
        .0;
    let messages = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>();
    assert!(cursor.read(messages).any(|entry| {
        entry.owner == ID
            && matches!(entry.event, ExtensionModelEvent::WindowCreated(ref window) if window.id == id)
    }));
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.layout,
        payload: ExtensionPopupCloseRequest,
    });
    fixture.app.update();
    let messages = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>();
    assert!(cursor.read(messages).any(|entry| {
        entry.owner == ID
            && matches!(entry.event, ExtensionModelEvent::WindowRemoved { window_id } if window_id == id)
    }));
}

#[test]
fn disposing_the_layout_retires_its_modal_and_virtual_window() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    fixture.open(&format!("chrome-extension://{ID}/popup/index.html#/unlock"));
    let popup = fixture.popup();
    fixture.app.world_mut().despawn(fixture.layout);
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_err());
    assert_eq!(
        fixture
            .dispatch("getAll", json!([{}]))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn closing_the_parent_returns_window_focus_to_an_existing_window() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    fixture.open(&format!("chrome-extension://{ID}/popup/index.html#/unlock"));
    let world = fixture.app.world_mut();
    let mut query = world.query::<&mut ExtensionModel>();
    let mut model = query.single_mut(world).unwrap();
    model.windows[0].id = 2;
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
    fixture.app.world_mut().despawn(fixture.layout);
    fixture.app.update();
    let messages = fixture
        .app
        .world()
        .resource::<Messages<VirtualWindowModelEvent>>();
    let focused = cursor.read(messages).find_map(|entry| {
        (entry.owner == ID)
            .then_some(&entry.event)
            .and_then(|event| match event {
                ExtensionModelEvent::WindowFocusChanged { window_id } => Some(*window_id),
                _ => None,
            })
    });
    assert_eq!(focused, Some(2));
}

#[test]
fn requests_in_one_frame_keep_one_popup_entity_and_the_latest_window() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let entities: Vec<_> = ["popup/index.html#/unlock", "authentication/confirm.html"]
        .into_iter()
        .map(|path| {
            fixture.spawn_request(
                "create",
                json!([{ "type": "popup", "url": format!("chrome-extension://{ID}/{path}") }]),
            )
        })
        .collect();
    fixture.app.update();
    let mut latest = 0;
    for entity in entities {
        let result = fixture.take_response(entity);
        latest = result["id"].as_i64().unwrap() as i32;
    }
    let popup = fixture.popup();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ExtensionWindowId>(popup)
            .unwrap()
            .0,
        latest
    );
    assert_eq!(
        fixture
            .dispatch("getAll", json!([{}]))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn removing_native_popup_preserves_matching_stack_and_closes_only_its_extra_tab() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let popup_url = format!("chrome-extension://{ID}/popup/index.html");
    fixture
        .app
        .world_mut()
        .get_mut::<vmux_ecs::PageMetadata>(fixture.stack)
        .unwrap()
        .url = popup_url.clone();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.stack)
        .insert(crate::host::model::ExtensionTabId(7));
    let extra_url = "https://example.com/confirmation";
    let extra = fixture
        .app
        .world_mut()
        .spawn((
            Stack::default(),
            vmux_ecs::PageMetadata {
                url: extra_url.into(),
                ..Default::default()
            },
            crate::host::model::ExtensionTabId(8),
        ))
        .id();
    {
        let world = fixture.app.world_mut();
        let mut model = world
            .query::<&mut ExtensionModel>()
            .single_mut(world)
            .unwrap();
        model.tabs[0].url = popup_url.clone();
    }
    let created = fixture.dispatch(
        "create",
        json!([{ "type": "popup", "url": [popup_url, extra_url] }]),
    );
    let id = created["id"].as_i64().unwrap();
    {
        let world = fixture.app.world_mut();
        let mut model = world
            .query::<&mut ExtensionModel>()
            .single_mut(world)
            .unwrap();
        let mut tab = model.tabs[0].clone();
        tab.id = 8;
        tab.url = extra_url.into();
        model.tabs.push(tab);
    }
    fixture.app.update();
    fixture.dispatch("remove", json!([id]));
    fixture.app.update();
    let closed: Vec<_> = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .drain()
        .map(|request| request.stack)
        .collect();
    assert_eq!(closed, [extra]);
    assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
}

#[test]
fn late_close_of_replaced_authentication_cannot_dismiss_the_current_popup() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let first = fixture.open(&format!("chrome-extension://{ID}/popup/index.html#/unlock"));
    let popup = fixture.popup();
    let next_url =
        format!("chrome-extension://{ID}/popup/index.html?singleActionPopout=fido#/fido2");
    let next = fixture.open(&next_url);
    assert_eq!(fixture.popup(), popup);
    assert_eq!(
        fixture.app.world().resource::<Navigations>().0,
        vec![(popup, next_url)]
    );
    fixture
        .app
        .world_mut()
        .write_message(CloseRequest { window_id: first });
    fixture.app.update();
    assert_eq!(fixture.popup(), popup);
    fixture.app.world_mut().trigger(Receive {
        webview: popup,
        payload: DismissRequest {
            channel: "vmux-extension-popup-close".into(),
            window_id: first,
        },
    });
    fixture.app.update();
    assert_eq!(fixture.popup(), popup);
    fixture.dispatch("remove", json!([next]));
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_err());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<CloseStackRequest>>()
            .is_empty()
    );
    assert_eq!(
        fixture
            .dispatch("getAll", json!([{}]))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn popup_cannot_navigate_to_another_extension_or_a_web_origin() {
    let mut fixture = Fixture::new(Some("popup/index.html"));
    let url = format!("chrome-extension://{ID}/popup/index.html#/unlock");
    let id = fixture.open(&url);
    let popup = fixture.popup();
    for target in [
        "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/popup.html",
        "https://example.com/",
    ] {
        fixture.app.world_mut().write_message(OpenRequest {
            extension_id: ID.into(),
            url: target.into(),
            window_id: id,
            host_window_id: Some(1),
        });
        fixture.app.update();
        assert_eq!(fixture.popup(), popup);
        assert_eq!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::PageMetadata>(popup)
                .unwrap()
                .url,
            url
        );
        assert!(fixture.app.world().resource::<Navigations>().0.is_empty());
    }
}
