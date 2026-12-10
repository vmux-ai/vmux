use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Component, Entity, IntoScheduleConfigs, MessageWriter, On, Query, With, Without,
};
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::{
    UiEmitJsonEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiReceiveRaw,
};

use crate::{
    HeaderName, HeaderValue, HttpReply, HttpRequest, HttpResponder, HttpResponse, HttpServerPlugin,
    HttpServerSet, Method, StatusCode,
};

const MAX_OUTBOX_FRAMES: usize = 256;
const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
const TOKEN_HEADER: &str = "x-vmux-token";

#[derive(Component, Clone, Debug)]
pub struct UiHttpBridge {
    pub page: Entity,
    pub page_url: String,
    pub token: String,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

#[derive(Clone, Copy)]
pub struct UiHttpBridgeOps<'a>(pub &'a UiHttpBridge);

impl UiHttpBridgeOps<'_> {
    pub fn generate_token() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    }

    pub fn new(page: Entity, page_url: impl Into<String>) -> UiHttpBridge {
        UiHttpBridge {
            page,
            page_url: page_url.into(),
            token: Self::generate_token(),
            allowed_origins: Vec::new(),
            allow_remote: false,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }

    pub fn verify_token(self, request: &HttpRequest) -> bool {
        if self.0.token.is_empty() {
            return false;
        }
        let candidate = request
            .headers
            .get(TOKEN_HEADER)
            .and_then(|value| value.to_str().ok())
            .or_else(|| {
                request
                    .headers
                    .get(http::header::AUTHORIZATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.strip_prefix("Bearer "))
            });
        let Some(candidate) = candidate else {
            return false;
        };
        let expected = self.0.token.as_bytes();
        let actual = candidate.as_bytes();
        let mut diff = expected.len() ^ actual.len();
        let shared = expected.len().min(actual.len());
        for index in 0..shared {
            diff |= usize::from(expected[index] ^ actual[index]);
        }
        diff == 0
    }

    pub fn is_allowed_host(self, request: &HttpRequest) -> bool {
        if self.0.allow_remote {
            return true;
        }
        if let Some(remote) = request.remote_addr
            && !remote.ip().is_loopback()
        {
            return false;
        }
        let Some(host_header) = request
            .headers
            .get(http::header::HOST)
            .and_then(|value| value.to_str().ok())
        else {
            return request.remote_addr.is_none();
        };
        let host = if let Some(rest) = host_header.strip_prefix('[') {
            rest.split_once(']').map(|(ipv6, _)| ipv6).unwrap_or("")
        } else {
            host_header
                .split_once(':')
                .map(|(name, _)| name)
                .unwrap_or(host_header)
        };
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
    }

    pub fn resolve_origin(self, request: &HttpRequest) -> Result<Option<String>, ()> {
        let Some(origin) = request
            .headers
            .get(http::header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
        else {
            return Ok(None);
        };
        if self
            .0
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Ok(Some(origin.to_string()));
        }
        if let Some(host) = request
            .headers
            .get(http::header::HOST)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            && (origin.eq_ignore_ascii_case(&format!("http://{host}"))
                || origin.eq_ignore_ascii_case(&format!("https://{host}")))
        {
            return Ok(Some(origin.to_string()));
        }
        Err(())
    }
}

#[derive(Component, Clone, Debug)]
pub struct UiHttpOutbox {
    epoch: String,
    next_cursor: u64,
    frames: Vec<(u64, String)>,
}

impl Default for UiHttpOutbox {
    fn default() -> Self {
        Self {
            epoch: uuid::Uuid::new_v4().simple().to_string(),
            next_cursor: 0,
            frames: Vec::new(),
        }
    }
}

pub struct UiHttpBridgePlugin;

impl Plugin for UiHttpBridgePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HttpServerPlugin>() {
            app.add_plugins(HttpServerPlugin);
        }
        app.add_observer(capture_emit).add_systems(
            Update,
            serve
                .in_set(HttpServerSet::Serve)
                .before(vmux_ecs::UiIpcSet::Dispatch),
        );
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
    fn is_pending(&self, entity: Entity) -> bool {
        self.responders
            .get(entity)
            .is_ok_and(|responder| responder.tx.is_some())
    }

    fn reply(&mut self, entity: Entity, origin: Option<&str>, response: HttpResponse) {
        let mut response = response
            .with_header(
                http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            )
            .with_header(
                HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            );
        if let Some(origin) = origin {
            response = response
                .with_header(http::header::ACCESS_CONTROL_ALLOW_ORIGIN, origin)
                .with_header(http::header::VARY, HeaderValue::from_static("Origin"))
                .with_header(
                    http::header::ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET, POST, OPTIONS"),
                )
                .with_header(
                    http::header::ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static("content-type, authorization, x-vmux-token"),
                );
        }
        if let Ok(mut responder) = self.responders.get_mut(entity) {
            HttpReply(&mut responder).respond(response);
        }
    }

    fn decode_event(
        &mut self,
        entity: Entity,
        origin: Option<&str>,
        request: &HttpRequest,
        bridge: &UiHttpBridge,
    ) -> Option<(String, Vec<u8>)> {
        if request.body.len() > bridge.max_event_bytes {
            self.reply(
                entity,
                origin,
                HttpResponse::text(StatusCode::PAYLOAD_TOO_LARGE, "event body too large"),
            );
            return None;
        }
        let Ok(parsed) = serde_json::from_slice::<IncomingUiEventBody>(&request.body) else {
            self.reply(
                entity,
                origin,
                HttpResponse::text(StatusCode::BAD_REQUEST, "invalid event json"),
            );
            return None;
        };
        let value = if parsed.payload.is_null() {
            serde_json::json!({})
        } else {
            parsed.payload
        };
        let Ok(payload) = serde_json::to_vec(&value) else {
            self.reply(
                entity,
                origin,
                HttpResponse::text(StatusCode::BAD_REQUEST, "invalid payload"),
            );
            return None;
        };
        Some((parsed.id, payload))
    }

    fn reply_ok(&mut self, entity: Entity, origin: Option<&str>) {
        let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        self.reply(entity, origin, body);
    }

    fn reply_poll(
        &mut self,
        entity: Entity,
        origin: Option<&str>,
        uri: &http::Uri,
        outbox: &UiHttpOutbox,
    ) {
        let payload = PollPayload(outbox).encode(uri);
        let body = HttpResponse::json(StatusCode::OK, &payload)
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        self.reply(entity, origin, body);
    }
}

struct PollPayload<'a>(&'a UiHttpOutbox);

impl PollPayload<'_> {
    fn encode(self, uri: &http::Uri) -> serde_json::Value {
        let since = uri
            .query()
            .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("since=")))
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(0);
        let reset = since > self.0.next_cursor
            || (since > 0
                && self
                    .0
                    .frames
                    .first()
                    .is_some_and(|(oldest, _)| *oldest > since.saturating_add(1)));
        let values: Vec<serde_json::Value> = self
            .0
            .frames
            .iter()
            .filter(|(cursor, _)| *cursor > since)
            .filter_map(|(_, json)| serde_json::from_str::<serde_json::Value>(json).ok())
            .collect();
        serde_json::json!({
            "cursor": self.0.next_cursor,
            "epoch": self.0.epoch,
            "reset": reset,
            "frames": values,
        })
    }
}

fn capture_emit(
    trigger: On<UiEmitJsonEvent>,
    mut bridges: Query<(&UiHttpBridge, &mut UiHttpOutbox)>,
) {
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

type PendingBridgeRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static ChildOf>, &'static HttpRequest),
    (With<HttpResponder>, Without<UiHttpBridge>),
>;

#[allow(clippy::too_many_arguments)]
fn serve(
    requests: PendingBridgeRequests,
    bridges: Query<(&UiHttpBridge, &UiHttpOutbox)>,
    authorities: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    mut incoming: MessageWriter<UiReceiveRaw>,
    mut responder: BridgeResponder,
) {
    for (entity, parent, request) in &requests {
        let path = request.uri.path();
        if !path.starts_with("/__vmux/ui/") || !responder.is_pending(entity) {
            continue;
        }
        let target_bridge = match parent {
            Some(child_of) => bridges.get(child_of.parent()).ok(),
            None => bridges.single().ok(),
        };
        let Some((bridge, outbox)) = target_bridge else {
            continue;
        };
        let ops = UiHttpBridgeOps(bridge);
        if !ops.is_allowed_host(request) {
            responder.reply(
                entity,
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden host"),
            );
            continue;
        }
        let Ok(origin) = ops.resolve_origin(request) else {
            responder.reply(
                entity,
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden origin"),
            );
            continue;
        };
        if request.method == Method::OPTIONS {
            responder.reply(
                entity,
                origin.as_deref(),
                HttpResponse::new(StatusCode::NO_CONTENT),
            );
            continue;
        }
        if !ops.verify_token(request) {
            responder.reply(
                entity,
                origin.as_deref(),
                HttpResponse::text(StatusCode::UNAUTHORIZED, "unauthorized"),
            );
            continue;
        }
        let authority = authorities
            .get(bridge.page)
            .map(|(generation, rev, epoch)| (generation.0, rev.0, epoch.0))
            .unwrap_or((1, 1, 1));
        match (request.method.clone(), path) {
            (Method::POST, "/__vmux/ui/ready") => {
                incoming.write(UiReceiveRaw::from_json(
                    bridge.page,
                    bridge.page_url.clone(),
                    authority,
                    PageReady::id(),
                    "{}",
                ));
                responder.reply_ok(entity, origin.as_deref());
            }
            (Method::POST, "/__vmux/ui/event") => {
                if let Some((id, payload)) =
                    responder.decode_event(entity, origin.as_deref(), request, bridge)
                {
                    incoming.write(UiReceiveRaw::from_json(
                        bridge.page,
                        bridge.page_url.clone(),
                        authority,
                        id,
                        payload,
                    ));
                    responder.reply_ok(entity, origin.as_deref());
                }
            }
            (Method::GET, "/__vmux/ui/poll") => {
                responder.reply_poll(entity, origin.as_deref(), &request.uri, outbox);
            }
            _ => {
                responder.reply(entity, origin.as_deref(), HttpResponse::not_found());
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
    use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter, UiSurface};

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

    fn send_http(
        app: &mut App,
        method: Method,
        uri: &str,
        headers: http::HeaderMap,
        body: Vec<u8>,
    ) -> HttpResponse {
        let (tx, mut rx) = oneshot::channel();
        app.world_mut().spawn((
            HttpRequest {
                method,
                uri: uri.parse().unwrap(),
                headers,
                body,
                remote_addr: Some("127.0.0.1:42424".parse().unwrap()),
            },
            HttpResponder { tx: Some(tx) },
        ));
        app.update();
        rx.try_recv().expect("bridge must answer request")
    }

    fn authed_headers(token: &str, origin: Option<&str>) -> http::HeaderMap {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::header::HOST,
            HeaderValue::from_static("127.0.0.1:3030"),
        );
        headers.insert(
            HeaderName::from_static(TOKEN_HEADER),
            HeaderValue::from_str(token).unwrap(),
        );
        if let Some(origin) = origin {
            headers.insert(http::header::ORIGIN, HeaderValue::from_str(origin).unwrap());
        }
        headers
    }

    #[test]
    fn http_bridge_enforces_token_host_origin_and_round_trips_events() {
        let mut app = App::new();
        app.add_plugins((
            UiPlugin::<BridgeTestState, BridgeBumpEvent>::default(),
            UiHttpBridgePlugin,
        ))
        .init_resource::<Total>()
        .add_observer(on_bump);
        let page = app
            .world_mut()
            .spawn(
                UiSurface::new(
                    "http://127.0.0.1:3030/",
                    "JS Bridge Test",
                    &[
                        BridgeTestState::PERMISSION,
                        BridgeBumpEvent::PERMISSION,
                        PageReady::PERMISSION,
                    ],
                )
                .json(),
            )
            .id();
        let mut bridge = UiHttpBridgeOps::new(page, "http://127.0.0.1:3030/");
        bridge.allowed_origins.push("http://localhost:5173".into());
        let token = bridge.token.clone();
        app.world_mut().spawn((bridge, UiHttpOutbox::default()));
        app.world_mut()
            .run_system_once(move |mut writer: UiStateWriter<BridgeTestState>| {
                writer.push(page, BridgeTestState { value: 1 });
            })
            .unwrap();
        app.update();

        let mut no_token = http::HeaderMap::new();
        no_token.insert(
            http::header::HOST,
            HeaderValue::from_static("127.0.0.1:3030"),
        );
        let unauth = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0",
            no_token,
            Vec::new(),
        );
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let evil_origin = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0",
            authed_headers(&token, Some("https://evil.example")),
            Vec::new(),
        );
        assert_eq!(evil_origin.status(), StatusCode::FORBIDDEN);
        assert!(
            evil_origin
                .headers()
                .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none()
        );

        let mut rebind_headers = authed_headers(&token, None);
        rebind_headers.insert(
            http::header::HOST,
            HeaderValue::from_static("evil.example:3030"),
        );
        let rebind = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0",
            rebind_headers,
            Vec::new(),
        );
        assert_eq!(rebind.status(), StatusCode::FORBIDDEN);

        let poll1 = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=0",
            authed_headers(&token, Some("http://localhost:5173")),
            Vec::new(),
        );
        assert_eq!(poll1.status(), StatusCode::OK);
        assert_eq!(
            poll1
                .headers()
                .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "http://localhost:5173"
        );
        assert_eq!(
            poll1.headers().get(http::header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let parsed1: serde_json::Value = serde_json::from_slice(poll1.body()).unwrap();
        assert_eq!(parsed1["cursor"], 1);
        assert_eq!(parsed1["frames"][0]["payload"]["value"], 1);

        let ev_body = serde_json::to_vec(&serde_json::json!({
            "id": BridgeBumpEvent::id(),
            "payload": { "delta": 4 }
        }))
        .unwrap();
        let post = send_http(
            &mut app,
            Method::POST,
            "/__vmux/ui/event",
            authed_headers(&token, Some("http://127.0.0.1:3030")),
            ev_body,
        );
        assert_eq!(post.status(), StatusCode::OK);
        assert_eq!(app.world().resource::<Total>().0, 4);

        let poll2 = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=1",
            authed_headers(&token, None),
            Vec::new(),
        );
        assert!(
            poll2
                .headers()
                .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none()
        );
        let parsed2: serde_json::Value = serde_json::from_slice(poll2.body()).unwrap();
        assert_eq!(parsed2["cursor"], 2);
        assert_eq!(parsed2["reset"], false);
        assert!(parsed2["epoch"].as_str().is_some_and(|e| !e.is_empty()));
        assert_eq!(parsed2["frames"][0]["kind"], "updates");
        assert_eq!(parsed2["frames"][0]["payload"][0]["value"], 4);

        let reset_poll = send_http(
            &mut app,
            Method::GET,
            "/__vmux/ui/poll?since=99",
            authed_headers(&token, None),
            Vec::new(),
        );
        let reset_parsed: serde_json::Value = serde_json::from_slice(reset_poll.body()).unwrap();
        assert_eq!(reset_parsed["reset"], true);

        let other_server = app.world_mut().spawn_empty().id();
        let (other_tx, mut other_rx) = oneshot::channel();
        app.world_mut().spawn((
            ChildOf(other_server),
            HttpRequest {
                method: Method::POST,
                uri: "/__vmux/ui/event".parse().unwrap(),
                headers: authed_headers(&token, None),
                body: serde_json::to_vec(&serde_json::json!({
                    "id": BridgeBumpEvent::id(),
                    "payload": { "delta": 100 }
                }))
                .unwrap(),
                remote_addr: Some("127.0.0.1:42424".parse().unwrap()),
            },
            HttpResponder { tx: Some(other_tx) },
        ));
        app.update();
        assert!(other_rx.try_recv().is_err());
        assert_eq!(app.world().resource::<Total>().0, 4);
    }
}
