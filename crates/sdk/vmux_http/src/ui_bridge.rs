use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Component, Entity, IntoScheduleConfigs, MessageWriter, On, Query, With, Without,
};
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::{UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiJsonEmit, UiJsonReceive};

use crate::{
    HeaderValue, HttpReply, HttpRequest, HttpResponder, HttpResponse, HttpServerPlugin,
    HttpServerSet, Method, StatusCode,
};

const MAX_OUTBOX_FRAMES: usize = 256;

#[derive(Component, Clone, Debug)]
pub struct UiHttpBridge {
    pub page: Entity,
    pub page_url: String,
}

#[derive(Component, Clone, Debug, Default)]
pub struct UiHttpOutbox {
    next_cursor: u64,
    frames: Vec<(u64, String)>,
}

pub struct UiHttpBridgePlugin;

impl Plugin for UiHttpBridgePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HttpServerPlugin>() {
            app.add_plugins(HttpServerPlugin);
        }
        app.add_observer(capture_emit)
            .add_systems(Update, serve.in_set(HttpServerSet::Serve));
    }
}

#[derive(Deserialize)]
struct IncomingUiEventBody {
    id: String,
    #[serde(default)]
    payload: serde_json::Value,
}

#[derive(SystemParam)]
struct BridgeResponder<'w, 's> {
    responders: Query<'w, 's, &'static mut HttpResponder>,
}

impl BridgeResponder<'_, '_> {
    fn reply_cors(&mut self, entity: Entity, response: HttpResponse) {
        let with_cors = response
            .with_header(
                http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            )
            .with_header(
                http::header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, OPTIONS"),
            )
            .with_header(
                http::header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("content-type"),
            );
        if let Ok(mut responder) = self.responders.get_mut(entity) {
            HttpReply(&mut responder).respond(with_cors);
        }
    }

    fn parse_since(uri: &http::Uri) -> u64 {
        uri.query()
            .and_then(|query| {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("since="))
                    .and_then(|raw| raw.parse::<u64>().ok())
            })
            .unwrap_or(0)
    }
}

fn capture_emit(trigger: On<UiJsonEmit>, mut bridges: Query<(&UiHttpBridge, &mut UiHttpOutbox)>) {
    let event = trigger.event();
    let mut delivered = false;
    for (bridge, mut outbox) in &mut bridges {
        if bridge.page != event.target {
            continue;
        }
        outbox.next_cursor = outbox.next_cursor.saturating_add(1);
        let cursor = outbox.next_cursor;
        outbox.frames.push((cursor, event.json.clone()));
        if outbox.frames.len() > MAX_OUTBOX_FRAMES {
            let excess = outbox.frames.len() - MAX_OUTBOX_FRAMES;
            outbox.frames.drain(..excess);
        }
        delivered = true;
    }
    if delivered {
        event.receipt.mark_delivered();
    }
}

type PendingBridgeRequests<'w, 's> =
    Query<'w, 's, (Entity, &'static HttpRequest), (With<HttpResponder>, Without<UiHttpBridge>)>;

#[allow(clippy::too_many_arguments)]
fn serve(
    requests: PendingBridgeRequests,
    bridges: Query<(&UiHttpBridge, &UiHttpOutbox)>,
    authorities: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    mut incoming: MessageWriter<UiJsonReceive>,
    mut responder: BridgeResponder,
) {
    let Ok((bridge, outbox)) = bridges.single() else {
        return;
    };
    let authority = authorities
        .get(bridge.page)
        .map(|(generation, rev, epoch)| (generation.0, rev.0, epoch.0))
        .unwrap_or((1, 1, 1));
    for (entity, request) in &requests {
        let path = request.uri.path();
        if !path.starts_with("/__vmux/ui/") {
            continue;
        }
        if request.method == Method::OPTIONS {
            responder.reply_cors(entity, HttpResponse::new(StatusCode::NO_CONTENT));
            continue;
        }
        match (request.method.clone(), path) {
            (Method::POST, "/__vmux/ui/ready") => {
                incoming.write(UiJsonReceive {
                    page: bridge.page,
                    id: PageReady::id().to_string(),
                    payload: "{}".to_string(),
                    page_url: bridge.page_url.clone(),
                    generation: authority.0,
                    navigation_revision: authority.1,
                    ipc_epoch: authority.2,
                });
                let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
                    .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
                responder.reply_cors(entity, body);
            }
            (Method::POST, "/__vmux/ui/event") => {
                let Ok(parsed) = serde_json::from_slice::<IncomingUiEventBody>(&request.body)
                else {
                    responder.reply_cors(
                        entity,
                        HttpResponse::text(StatusCode::BAD_REQUEST, "invalid event json"),
                    );
                    continue;
                };
                let value = if parsed.payload.is_null() {
                    serde_json::json!({})
                } else {
                    parsed.payload
                };
                let Ok(payload) = serde_json::to_string(&value) else {
                    responder.reply_cors(
                        entity,
                        HttpResponse::text(StatusCode::BAD_REQUEST, "invalid payload"),
                    );
                    continue;
                };
                incoming.write(UiJsonReceive {
                    page: bridge.page,
                    id: parsed.id,
                    payload,
                    page_url: bridge.page_url.clone(),
                    generation: authority.0,
                    navigation_revision: authority.1,
                    ipc_epoch: authority.2,
                });
                let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
                    .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
                responder.reply_cors(entity, body);
            }
            (Method::GET, "/__vmux/ui/poll") => {
                let since = BridgeResponder::parse_since(&request.uri);
                let values: Vec<serde_json::Value> = outbox
                    .frames
                    .iter()
                    .filter(|(cursor, _)| *cursor > since)
                    .filter_map(|(_, json)| serde_json::from_str::<serde_json::Value>(json).ok())
                    .collect();
                let payload = serde_json::json!({
                    "cursor": outbox.next_cursor,
                    "frames": values,
                });
                let body = HttpResponse::json(StatusCode::OK, &payload)
                    .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
                responder.reply_cors(entity, body);
            }
            _ => {
                responder.reply_cors(entity, HttpResponse::not_found());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{ResMut, Resource};
    use bevy_ecs::system::RunSystemOnce;
    use tokio::sync::oneshot;
    use vmux_ecs::{UiEvent, UiJsonBridgePlugin, UiStateWriter, UiSurface};

    #[vmux_api::ui_state(Default, Eq)]
    struct BridgeTestState {
        value: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct BridgeBumpEvent {
        delta: i32,
    }

    #[derive(Resource, Default)]
    struct Total(i32);

    fn on_bump(
        trigger: On<UiEvent<BridgeBumpEvent>>,
        mut total: ResMut<Total>,
        mut writer: UiStateWriter<BridgeTestState>,
    ) {
        total.0 += trigger.event().delta;
        writer.push(trigger.event().page, BridgeTestState { value: total.0 });
    }

    fn send_http(app: &mut App, method: Method, uri: &str, body: Vec<u8>) -> HttpResponse {
        let (tx, mut rx) = oneshot::channel();
        app.world_mut().spawn((
            HttpRequest {
                method,
                uri: uri.parse().unwrap(),
                headers: http::HeaderMap::new(),
                body,
                remote_addr: None,
            },
            HttpResponder { tx: Some(tx) },
        ));
        app.update();
        rx.try_recv().expect("bridge must answer request")
    }

    #[test]
    fn http_bridge_round_trips_ready_poll_and_ui_event() {
        let mut app = App::new();
        app.add_plugins((
            UiJsonBridgePlugin::<BridgeTestState, BridgeBumpEvent>::default(),
            UiHttpBridgePlugin,
        ))
        .init_resource::<Total>()
        .add_observer(on_bump);
        let page = app
            .world_mut()
            .spawn(UiSurface::new(
                "http://127.0.0.1:3030/",
                "JS Bridge Test",
                &[
                    BridgeTestState::PERMISSION,
                    BridgeBumpEvent::PERMISSION,
                    PageReady::PERMISSION,
                ],
            ))
            .id();
        app.world_mut().spawn((
            UiHttpBridge {
                page,
                page_url: "http://127.0.0.1:3030/".into(),
            },
            UiHttpOutbox::default(),
        ));
        app.world_mut()
            .run_system_once(move |mut writer: UiStateWriter<BridgeTestState>| {
                writer.push(page, BridgeTestState { value: 1 });
            })
            .unwrap();
        app.update();

        let poll1 = send_http(&mut app, Method::GET, "/__vmux/ui/poll?since=0", Vec::new());
        assert_eq!(poll1.status(), StatusCode::OK);
        let parsed1: serde_json::Value = serde_json::from_slice(poll1.body()).unwrap();
        assert_eq!(parsed1["cursor"], 1);
        assert_eq!(parsed1["frames"][0]["payload"]["value"], 1);

        let ev_body = serde_json::to_vec(&serde_json::json!({
            "id": BridgeBumpEvent::id(),
            "payload": { "delta": 4 }
        }))
        .unwrap();
        let post = send_http(&mut app, Method::POST, "/__vmux/ui/event", ev_body);
        assert_eq!(post.status(), StatusCode::OK);
        app.update();
        assert_eq!(app.world().resource::<Total>().0, 4);

        let poll2 = send_http(&mut app, Method::GET, "/__vmux/ui/poll?since=1", Vec::new());
        let parsed2: serde_json::Value = serde_json::from_slice(poll2.body()).unwrap();
        assert_eq!(parsed2["cursor"], 2);
        assert_eq!(parsed2["frames"][0]["kind"], "updates");
        assert_eq!(parsed2["frames"][0]["payload"][0]["value"], 4);
    }
}
