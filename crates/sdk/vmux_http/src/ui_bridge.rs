use std::collections::HashMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, IntoScheduleConfigs, MessageWriter, On, Query, Res, With,
    Without,
};
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_ecs::{
    Shutdown, ShutdownSet, UiEmitJsonEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiReceiveRaw,
};

use crate::{
    HeaderName, HeaderValue, HttpReply, HttpRequest, HttpResponder, HttpResponse, HttpServerPlugin,
    HttpServerSet, Method, StatusCode,
};

pub use ops::{UiHttpBridge, UiHttpBridgeOps};
pub use poll::UiHttpOutbox;
use poll::{MAX_OUTBOX_FRAMES, PollPayload};

mod ops;
mod poll;
#[cfg(test)]
mod tests;

const MAX_PENDING_POLLS_PER_BRIDGE: usize = 16;

struct PollTimeout;

#[derive(Component, Clone, Debug)]
struct PendingUiPoll {
    bridge: Entity,
    since: u64,
    origin: Option<String>,
}

pub struct UiHttpBridgePlugin;

impl Plugin for UiHttpBridgePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HttpServerPlugin>() {
            app.add_plugins(HttpServerPlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<PollTimeout>::default())
            .add_observer(capture_emit)
            .add_observer(on_poll_timeout)
            .add_systems(
                Update,
                (
                    serve
                        .in_set(HttpServerSet::Serve)
                        .before(vmux_ecs::UiIpcSet::Dispatch),
                    flush_pending_polls
                        .after(HttpServerSet::Serve)
                        .before(HttpServerSet::Reap),
                ),
            )
            .add_systems(Shutdown, drain_pending_polls.in_set(ShutdownSet::Drain));
    }
}

#[derive(Deserialize)]
struct IncomingUiEventBody {
    id: String,
    #[serde(default)]
    payload: serde_json::Value,
}

struct EventBodyDecoder<'a>(&'a HttpRequest);

impl EventBodyDecoder<'_> {
    fn decode(self, max_bytes: usize) -> Result<(String, Vec<u8>), HttpResponse> {
        if self.0.body.len() > max_bytes {
            return Err(HttpResponse::text(
                StatusCode::PAYLOAD_TOO_LARGE,
                "event body too large",
            ));
        }
        let parsed = serde_json::from_slice::<IncomingUiEventBody>(&self.0.body)
            .map_err(|_| HttpResponse::text(StatusCode::BAD_REQUEST, "invalid event json"))?;
        let value = if parsed.payload.is_null() {
            serde_json::json!({})
        } else {
            parsed.payload
        };
        let payload = serde_json::to_vec(&value)
            .map_err(|_| HttpResponse::text(StatusCode::BAD_REQUEST, "invalid payload"))?;
        Ok((parsed.id, payload))
    }
}

#[derive(SystemParam)]
struct BridgeResponder<'w, 's> {
    responders: Query<'w, 's, &'static mut HttpResponder>,
}

impl BridgeResponder<'_, '_> {
    fn is_pending(&self, entity: Entity) -> bool {
        self.responders
            .get(entity)
            .is_ok_and(|responder| responder.tx.as_ref().is_some_and(|tx| !tx.is_closed()))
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

    fn reply_ok(&mut self, entity: Entity, origin: Option<&str>) {
        let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        self.reply(entity, origin, body);
    }

    fn reply_poll_since(
        &mut self,
        entity: Entity,
        origin: Option<&str>,
        since: u64,
        outbox: &UiHttpOutbox,
    ) {
        let payload = PollPayload(outbox).encode_since(since);
        let body = HttpResponse::json(StatusCode::OK, &payload)
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        self.reply(entity, origin, body);
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_poll(
        &mut self,
        entity: Entity,
        bridge_entity: Entity,
        origin: Option<String>,
        request: &HttpRequest,
        outbox: &UiHttpOutbox,
        clock: &Clock,
        active_polls: &mut HashMap<Entity, usize>,
        commands: &mut Commands,
    ) {
        let since = PollPayload::parse_since(&request.uri);
        let wait_ms = PollPayload::parse_wait_ms(&request.uri);
        if wait_ms > 0 && !PollPayload(outbox).has_pending(since) {
            let count = active_polls.entry(bridge_entity).or_default();
            if *count >= MAX_PENDING_POLLS_PER_BRIDGE {
                self.reply(
                    entity,
                    origin.as_deref(),
                    HttpResponse::text(StatusCode::TOO_MANY_REQUESTS, "too many pending polls"),
                );
            } else {
                *count += 1;
                commands.entity(entity).insert((
                    PendingUiPoll {
                        bridge: bridge_entity,
                        since,
                        origin,
                    },
                    Deadline::<PollTimeout>::after(clock, Duration::from_millis(wait_ms)),
                ));
            }
        } else {
            self.reply_poll_since(entity, origin.as_deref(), since, outbox);
        }
    }
}

fn capture_emit(
    trigger: On<UiEmitJsonEvent>,
    mut bridges: Query<(Entity, &UiHttpBridge, &mut UiHttpOutbox)>,
    polls: Query<(Entity, &PendingUiPoll)>,
    mut responder: BridgeResponder,
    mut commands: Commands,
) {
    let event = trigger.event();
    let mut delivered = false;
    for (bridge_entity, bridge, mut outbox) in &mut bridges {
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
        for (poll_entity, poll) in &polls {
            if poll.bridge == bridge_entity
                && responder.is_pending(poll_entity)
                && PollPayload(&outbox).has_pending(poll.since)
            {
                responder.reply_poll_since(
                    poll_entity,
                    poll.origin.as_deref(),
                    poll.since,
                    &outbox,
                );
                commands
                    .entity(poll_entity)
                    .remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            }
        }
    }
    if delivered {
        event.receipt.mark_delivered();
    }
}

type PendingBridgeRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static ChildOf>, &'static HttpRequest),
    (
        With<HttpResponder>,
        Without<UiHttpBridge>,
        Without<PendingUiPoll>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn serve(
    requests: PendingBridgeRequests,
    pending_polls: Query<&PendingUiPoll>,
    bridges: Query<(Entity, &UiHttpBridge, &UiHttpOutbox)>,
    authorities: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    clock: Res<Clock>,
    mut incoming: MessageWriter<UiReceiveRaw>,
    mut responder: BridgeResponder,
    mut commands: Commands,
) {
    let mut active_polls: HashMap<Entity, usize> = HashMap::new();
    for poll in &pending_polls {
        *active_polls.entry(poll.bridge).or_default() += 1;
    }
    for (entity, parent, request) in &requests {
        let path = request.uri.path();
        if !path.starts_with("/__vmux/ui/") || !responder.is_pending(entity) {
            continue;
        }
        let target_bridge = match parent {
            Some(child_of) => bridges.get(child_of.parent()).ok(),
            None => bridges.single().ok(),
        };
        let Some((bridge_entity, bridge, outbox)) = target_bridge else {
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
                match EventBodyDecoder(request).decode(bridge.max_event_bytes) {
                    Ok((id, payload)) => {
                        incoming.write(UiReceiveRaw::from_json(
                            bridge.page,
                            bridge.page_url.clone(),
                            authority,
                            id,
                            payload,
                        ));
                        responder.reply_ok(entity, origin.as_deref());
                    }
                    Err(err_response) => responder.reply(entity, origin.as_deref(), err_response),
                }
            }
            (Method::GET, "/__vmux/ui/poll") => {
                responder.handle_poll(
                    entity,
                    bridge_entity,
                    origin,
                    request,
                    outbox,
                    &clock,
                    &mut active_polls,
                    &mut commands,
                );
            }
            _ => {
                responder.reply(entity, origin.as_deref(), HttpResponse::not_found());
            }
        }
    }
}

fn flush_pending_polls(
    polls: Query<(Entity, &PendingUiPoll)>,
    bridges: Query<&UiHttpOutbox, With<UiHttpBridge>>,
    mut responder: BridgeResponder,
    mut commands: Commands,
) {
    for (entity, poll) in &polls {
        if !responder.is_pending(entity) {
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            continue;
        }
        let Ok(outbox) = bridges.get(poll.bridge) else {
            responder.reply(entity, poll.origin.as_deref(), HttpResponse::not_found());
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            continue;
        };
        if PollPayload(outbox).has_pending(poll.since) {
            responder.reply_poll_since(entity, poll.origin.as_deref(), poll.since, outbox);
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
        }
    }
}

fn drain_pending_polls(
    polls: Query<(Entity, &PendingUiPoll)>,
    bridges: Query<&UiHttpOutbox, With<UiHttpBridge>>,
    mut responder: BridgeResponder,
    mut commands: Commands,
) {
    for (entity, poll) in &polls {
        if responder.is_pending(entity) {
            if let Ok(outbox) = bridges.get(poll.bridge) {
                responder.reply_poll_since(entity, poll.origin.as_deref(), poll.since, outbox);
            } else {
                responder.reply(
                    entity,
                    poll.origin.as_deref(),
                    HttpResponse::text(StatusCode::SERVICE_UNAVAILABLE, "shutting down"),
                );
            }
        }
        commands
            .entity(entity)
            .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
    }
}

fn on_poll_timeout(
    trigger: On<DeadlineReached<PollTimeout>>,
    polls: Query<&PendingUiPoll>,
    bridges: Query<&UiHttpOutbox, With<UiHttpBridge>>,
    mut responder: BridgeResponder,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(poll) = polls.get(entity) else {
        return;
    };
    if let Ok(outbox) = bridges.get(poll.bridge) {
        responder.reply_poll_since(entity, poll.origin.as_deref(), poll.since, outbox);
    } else {
        responder.reply(entity, poll.origin.as_deref(), HttpResponse::not_found());
    }
    commands
        .entity(entity)
        .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
}
