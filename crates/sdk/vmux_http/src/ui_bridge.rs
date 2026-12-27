use std::collections::HashMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Add, ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageWriter, On,
    Query, Res, Resource, With, Without,
};
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_ecs::{
    RegisteredUiPermissions, Shutdown, ShutdownSet, UiEmitJsonEvent, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcSet, UiReceiveRaw,
};

use crate::{
    HeaderName, HeaderValue, HttpCall, HttpResponder, HttpResponse, HttpServerSet, Method,
    StatusCode,
};

use ops::{EventBodyDecoder, attach_session};
pub use ops::{WebSession, WebSessionConfig, WebSessionOps};
pub use poll::WebSessionOutbox;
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

#[vmux_ecs::system_set]
pub enum WebSessionSet {
    Serve,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SessionPluginInstalled;

#[derive(Clone, Copy, Debug, Default)]
pub struct WebSessionPlugin;

impl Plugin for WebSessionPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<SessionPluginInstalled>() {
            return;
        }
        app.init_resource::<SessionPluginInstalled>()
            .configure_sets(
                Update,
                WebSessionSet::Serve
                    .in_set(HttpServerSet::Serve)
                    .before(UiIpcSet::Dispatch),
            )
            .add_plugins(DeadlinePlugin::<PollTimeout>::default())
            .add_message::<UiReceiveRaw>()
            .add_observer(attach_session_on_add)
            .add_observer(capture_emit)
            .add_observer(on_poll_timeout)
            .add_systems(
                Update,
                (
                    serve.in_set(WebSessionSet::Serve),
                    flush_pending_polls
                        .after(HttpServerSet::Serve)
                        .before(HttpServerSet::Reap),
                ),
            )
            .add_systems(Shutdown, drain_pending_polls.in_set(ShutdownSet::Drain));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TimePlugin>(),
            "WebSessionPlugin requires TimePlugin"
        );
    }
}

fn attach_session_on_add(
    trigger: On<Add<WebSessionConfig>>,
    configs: Query<&WebSessionConfig>,
    registered: Option<Res<RegisteredUiPermissions>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(config) = configs.get(entity) else {
        return;
    };
    attach_session(entity, config, registered.as_deref(), &mut commands);
}

struct BridgeResponse(HttpResponse);

impl From<(Option<&str>, HttpResponse)> for BridgeResponse {
    fn from((origin, response): (Option<&str>, HttpResponse)) -> Self {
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
        Self(response)
    }
}

impl From<Option<&str>> for BridgeResponse {
    fn from(origin: Option<&str>) -> Self {
        let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        Self::from((origin, body))
    }
}

impl From<(Option<&str>, u64, &WebSessionOutbox)> for BridgeResponse {
    fn from((origin, since, outbox): (Option<&str>, u64, &WebSessionOutbox)) -> Self {
        let payload = PollPayload(outbox).encode_since(since);
        let body = HttpResponse::json(StatusCode::OK, &payload)
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        Self::from((origin, body))
    }
}

#[derive(Clone, Copy)]
struct SentReply;

impl
    From<(
        &mut Query<'_, '_, &mut HttpResponder>,
        Entity,
        BridgeResponse,
    )> for SentReply
{
    fn from(
        (responders, entity, response): (
            &mut Query<'_, '_, &mut HttpResponder>,
            Entity,
            BridgeResponse,
        ),
    ) -> Self {
        if let Ok(mut responder) = responders.get_mut(entity)
            && let Some(tx) = responder.tx.take()
        {
            let _ = tx.send(response.0);
        }
        Self
    }
}

fn capture_emit(
    trigger: On<UiEmitJsonEvent>,
    mut bridges: Query<(Entity, &WebSession, &mut WebSessionOutbox)>,
    polls: Query<(Entity, &PendingUiPoll)>,
    mut responders: Query<&mut HttpResponder>,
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
            let pending = responders
                .get(poll_entity)
                .is_ok_and(|responder| responder.tx.as_ref().is_some_and(|tx| !tx.is_closed()));
            if poll.bridge == bridge_entity
                && pending
                && PollPayload(&outbox).has_pending(poll.since)
            {
                let _ = SentReply::from((
                    &mut responders,
                    poll_entity,
                    BridgeResponse::from((poll.origin.as_deref(), poll.since, &*outbox)),
                ));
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

#[derive(Clone, Copy)]
struct PollHandled;

impl
    From<(
        &mut Query<'_, '_, &mut HttpResponder>,
        &mut Commands<'_, '_>,
        Entity,
        (Entity, &WebSessionOutbox),
        Option<String>,
        &HttpCall,
        &Clock,
        &mut HashMap<Entity, usize>,
    )> for PollHandled
{
    fn from(
        (
            responders,
            commands,
            entity,
            (bridge_entity, outbox),
            origin,
            request,
            clock,
            active_polls,
        ): (
            &mut Query<'_, '_, &mut HttpResponder>,
            &mut Commands<'_, '_>,
            Entity,
            (Entity, &WebSessionOutbox),
            Option<String>,
            &HttpCall,
            &Clock,
            &mut HashMap<Entity, usize>,
        ),
    ) -> Self {
        let since = PollPayload::parse_since(&request.uri);
        let wait_ms = PollPayload::parse_wait_ms(&request.uri);
        if wait_ms > 0 && !PollPayload(outbox).has_pending(since) {
            let count = active_polls.entry(bridge_entity).or_default();
            if *count >= MAX_PENDING_POLLS_PER_BRIDGE {
                let _ = SentReply::from((
                    responders,
                    entity,
                    BridgeResponse::from((
                        origin.as_deref(),
                        HttpResponse::text(StatusCode::TOO_MANY_REQUESTS, "too many pending polls"),
                    )),
                ));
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
            let _ = SentReply::from((
                responders,
                entity,
                BridgeResponse::from((origin.as_deref(), since, outbox)),
            ));
        }
        Self
    }
}

struct AuthorizedOrigin(Option<String>);

impl TryFrom<(&WebSession, &HttpCall)> for AuthorizedOrigin {
    type Error = BridgeResponse;

    fn try_from((bridge, request): (&WebSession, &HttpCall)) -> Result<Self, BridgeResponse> {
        let ops = WebSessionOps(bridge);
        if !ops.is_allowed_host(request) {
            return Err(BridgeResponse::from((
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden host"),
            )));
        }
        let Ok(origin) = ops.resolve_origin(request) else {
            return Err(BridgeResponse::from((
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden origin"),
            )));
        };
        if request.method == Method::OPTIONS {
            return Err(BridgeResponse::from((
                origin.as_deref(),
                HttpResponse::new(StatusCode::NO_CONTENT),
            )));
        }
        if !ops.verify_token(request) {
            return Err(BridgeResponse::from((
                origin.as_deref(),
                HttpResponse::text(StatusCode::UNAUTHORIZED, "unauthorized"),
            )));
        }
        Ok(Self(origin))
    }
}

fn serve(
    requests: Query<
        (Entity, Option<&ChildOf>, &HttpCall),
        (
            With<HttpResponder>,
            Without<WebSession>,
            Without<PendingUiPoll>,
        ),
    >,
    pending_polls: Query<&PendingUiPoll>,
    bridges: Query<(Entity, &WebSession, &WebSessionOutbox)>,
    authorities: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    clock: Res<Clock>,
    mut incoming: MessageWriter<UiReceiveRaw>,
    mut responders: Query<&mut HttpResponder>,
    mut commands: Commands,
) {
    let mut active_polls: HashMap<Entity, usize> = HashMap::new();
    for poll in &pending_polls {
        *active_polls.entry(poll.bridge).or_default() += 1;
    }
    for (entity, parent, request) in &requests {
        let path = request.uri.path();
        let pending = responders
            .get(entity)
            .is_ok_and(|responder| responder.tx.as_ref().is_some_and(|tx| !tx.is_closed()));
        if !path.starts_with("/__vmux/ui/") || !pending {
            continue;
        }
        let target_bridge = match parent {
            Some(child_of) => bridges.get(child_of.parent()).ok(),
            None => bridges.single().ok(),
        };
        let Some((bridge_entity, bridge, outbox)) = target_bridge else {
            continue;
        };
        let origin = match AuthorizedOrigin::try_from((bridge, request)) {
            Ok(origin) => origin.0,
            Err(reply) => {
                let _ = SentReply::from((&mut responders, entity, reply));
                continue;
            }
        };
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
                let _ = SentReply::from((
                    &mut responders,
                    entity,
                    BridgeResponse::from(origin.as_deref()),
                ));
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
                        let _ = SentReply::from((
                            &mut responders,
                            entity,
                            BridgeResponse::from(origin.as_deref()),
                        ));
                    }
                    Err(err_response) => {
                        let reply = BridgeResponse::from((origin.as_deref(), *err_response));
                        let _ = SentReply::from((&mut responders, entity, reply));
                    }
                }
            }
            (Method::GET, "/__vmux/ui/poll") => {
                let _ = PollHandled::from((
                    &mut responders,
                    &mut commands,
                    entity,
                    (bridge_entity, outbox),
                    origin,
                    request,
                    &*clock,
                    &mut active_polls,
                ));
            }
            _ => {
                let reply = BridgeResponse::from((origin.as_deref(), HttpResponse::not_found()));
                let _ = SentReply::from((&mut responders, entity, reply));
            }
        }
    }
}

fn flush_pending_polls(
    polls: Query<(Entity, &PendingUiPoll)>,
    bridges: Query<&WebSessionOutbox, With<WebSession>>,
    mut responders: Query<&mut HttpResponder>,
    mut commands: Commands,
) {
    for (entity, poll) in &polls {
        let pending = responders
            .get(entity)
            .is_ok_and(|responder| responder.tx.as_ref().is_some_and(|tx| !tx.is_closed()));
        if !pending {
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            continue;
        }
        let Ok(outbox) = bridges.get(poll.bridge) else {
            let _ = SentReply::from((
                &mut responders,
                entity,
                BridgeResponse::from((poll.origin.as_deref(), HttpResponse::not_found())),
            ));
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            continue;
        };
        if PollPayload(outbox).has_pending(poll.since) {
            let _ = SentReply::from((
                &mut responders,
                entity,
                BridgeResponse::from((poll.origin.as_deref(), poll.since, outbox)),
            ));
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
        }
    }
}

fn drain_pending_polls(
    polls: Query<(Entity, &PendingUiPoll)>,
    bridges: Query<&WebSessionOutbox, With<WebSession>>,
    mut responders: Query<&mut HttpResponder>,
    mut commands: Commands,
) {
    for (entity, poll) in &polls {
        let pending = responders
            .get(entity)
            .is_ok_and(|responder| responder.tx.as_ref().is_some_and(|tx| !tx.is_closed()));
        if pending {
            let response = match bridges.get(poll.bridge) {
                Ok(outbox) => BridgeResponse::from((poll.origin.as_deref(), poll.since, outbox)),
                Err(_) => BridgeResponse::from((
                    poll.origin.as_deref(),
                    HttpResponse::text(StatusCode::SERVICE_UNAVAILABLE, "shutting down"),
                )),
            };
            let _ = SentReply::from((&mut responders, entity, response));
        }
        commands
            .entity(entity)
            .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
    }
}

fn on_poll_timeout(
    trigger: On<DeadlineReached<PollTimeout>>,
    polls: Query<&PendingUiPoll>,
    bridges: Query<&WebSessionOutbox, With<WebSession>>,
    mut responders: Query<&mut HttpResponder>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(poll) = polls.get(entity) else {
        return;
    };
    let response = match bridges.get(poll.bridge) {
        Ok(outbox) => BridgeResponse::from((poll.origin.as_deref(), poll.since, outbox)),
        Err(_) => BridgeResponse::from((poll.origin.as_deref(), HttpResponse::not_found())),
    };
    let _ = SentReply::from((&mut responders, entity, response));
    commands
        .entity(entity)
        .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
}
