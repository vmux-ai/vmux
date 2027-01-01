use std::collections::HashMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Add, ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageWriter, On,
    Query, Res, Resource, With, Without,
};
use vmux_ecs::channel::wire::{BinEvent, PageIcon, PageReady, UiEventPermissions};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_ecs::{
    PageMetadata, RegisteredUiPermissions, Shutdown, ShutdownSet, UiEmitJsonEvent, UiIpcEpoch,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady, UiIpcSet, UiReceiveRaw, UiWireFormat,
};

use crate::{Call, HttpServerSet, Method, Responder, Response, StatusCode};

pub use ops::{AllowedWebHost, WebSession, WebSessionConfig};
use ops::{AuthorizedOrigin, BridgeResponse, DecodedEventBody};
pub use poll::WebSessionOutbox;
use poll::{MAX_OUTBOX_FRAMES, PollPending, PollQuery};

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
    let server = trigger.event_target();
    let Ok(config) = configs.get(server) else {
        return;
    };
    let page = commands
        .spawn((
            PageMetadata {
                title: config.title.clone(),
                url: config.page_url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            UiEventPermissions {
                url: config.page_url,
                owns_subtree: false,
                permissions: &[PageReady::PERMISSION],
            },
            UiIpcReady,
            UiWireFormat::Json,
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
        ))
        .id();
    if !config.permissions.is_empty() {
        commands.spawn((
            ChildOf(page),
            UiEventPermissions {
                url: config.page_url,
                owns_subtree: false,
                permissions: config.permissions,
            },
        ));
    }
    if let Some(registered) = registered.as_deref() {
        for &permissions in &registered.0 {
            commands.spawn((
                ChildOf(page),
                UiEventPermissions {
                    url: config.page_url,
                    owns_subtree: false,
                    permissions,
                },
            ));
        }
    }
    let mut session = WebSession::from((page, config.page_url));
    if let Some(token) = &config.token
        && !token.is_empty()
    {
        session.token = token.clone();
    }
    session.allowed_origins = config.allowed_origins.clone();
    session.allow_remote = config.allow_remote;
    session.max_event_bytes = config.max_event_bytes;
    commands
        .entity(server)
        .insert((session, WebSessionOutbox::default()));
}

#[derive(Clone, Copy)]
struct SentReply;

impl From<(&mut Query<'_, '_, &mut Responder>, Entity, BridgeResponse)> for SentReply {
    fn from(
        (responders, entity, response): (
            &mut Query<'_, '_, &mut Responder>,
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
    mut responders: Query<&mut Responder>,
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
                && PollPending::from((&*outbox, poll.since)).0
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
        &mut Query<'_, '_, &mut Responder>,
        &mut Commands<'_, '_>,
        Entity,
        (Entity, &WebSessionOutbox),
        Option<String>,
        &Call,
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
            &mut Query<'_, '_, &mut Responder>,
            &mut Commands<'_, '_>,
            Entity,
            (Entity, &WebSessionOutbox),
            Option<String>,
            &Call,
            &Clock,
            &mut HashMap<Entity, usize>,
        ),
    ) -> Self {
        let PollQuery { since, wait_ms } = PollQuery::from(&request.uri);
        if wait_ms > 0 && !PollPending::from((outbox, since)).0 {
            let count = active_polls.entry(bridge_entity).or_default();
            if *count >= MAX_PENDING_POLLS_PER_BRIDGE {
                let _ = SentReply::from((
                    responders,
                    entity,
                    BridgeResponse::from((
                        origin.as_deref(),
                        Response::from((StatusCode::TOO_MANY_REQUESTS, "too many pending polls")),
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
                    Deadline::<PollTimeout>::from((&*clock, Duration::from_millis(wait_ms))),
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

fn serve(
    requests: Query<
        (Entity, Option<&ChildOf>, &Call),
        (With<Responder>, Without<WebSession>, Without<PendingUiPoll>),
    >,
    pending_polls: Query<&PendingUiPoll>,
    bridges: Query<(Entity, &WebSession, &WebSessionOutbox)>,
    authorities: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    clock: Res<Clock>,
    mut incoming: MessageWriter<UiReceiveRaw>,
    mut responders: Query<&mut Responder>,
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
                match DecodedEventBody::try_from((&request.0, bridge.max_event_bytes)) {
                    Ok(DecodedEventBody { id, payload }) => {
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
                let reply = BridgeResponse::from((
                    origin.as_deref(),
                    Response::from((StatusCode::NOT_FOUND, "not found")),
                ));
                let _ = SentReply::from((&mut responders, entity, reply));
            }
        }
    }
}

fn flush_pending_polls(
    polls: Query<(Entity, &PendingUiPoll)>,
    bridges: Query<&WebSessionOutbox, With<WebSession>>,
    mut responders: Query<&mut Responder>,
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
                BridgeResponse::from((
                    poll.origin.as_deref(),
                    Response::from((StatusCode::NOT_FOUND, "not found")),
                )),
            ));
            commands
                .entity(entity)
                .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
            continue;
        };
        if PollPending::from((outbox, poll.since)).0 {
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
    mut responders: Query<&mut Responder>,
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
                    Response::from((StatusCode::SERVICE_UNAVAILABLE, "shutting down")),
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
    mut responders: Query<&mut Responder>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(poll) = polls.get(entity) else {
        return;
    };
    let response = match bridges.get(poll.bridge) {
        Ok(outbox) => BridgeResponse::from((poll.origin.as_deref(), poll.since, outbox)),
        Err(_) => BridgeResponse::from((
            poll.origin.as_deref(),
            Response::from((StatusCode::NOT_FOUND, "not found")),
        )),
    };
    let _ = SentReply::from((&mut responders, entity, response));
    commands
        .entity(entity)
        .try_remove::<(PendingUiPoll, Deadline<PollTimeout>)>();
}
