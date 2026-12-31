use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, SequenceCounter};

use crate::protocol::{
    ApiRequest, ApiResponse, BridgeClientMessage, BridgeServerMessage, ExtensionApiError,
};

use super::super::BridgeAuthorizationRevoked;
use super::super::ExtensionEnvConfig;
use super::super::bridge::{
    BridgeAuthorization, BridgeInbound, ExtensionBridgeServer, SessionIsCurrent, SessionSend,
};
use super::super::method::{ExtensionApiSet, ExtensionCall};
use super::super::model::ExtensionModel;
use super::policy::AuthorizedRequest;
use super::subscribe::{PendingAck, PendingSubscribe, PendingUnsubscribe};
use super::{
    BridgeFatalReply, BridgeOrder, BridgeSubscription, CachedBridgeResponse, ConformanceWake,
    MAX_MESSAGES_PER_UPDATE, MAX_SEEN_REQUESTS, PendingBridgeEvent, SeenBridgeCall,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum IngressPhase {
    Revoke,
    Drain,
    Accept,
}

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(record_and_dispatch)
            .configure_sets(
                Update,
                (
                    IngressPhase::Revoke,
                    IngressPhase::Drain,
                    IngressPhase::Accept,
                )
                    .chain()
                    .in_set(ExtensionApiSet::Ingress),
            )
            .add_systems(
                Update,
                (revoke, ApplyDeferred).chain().in_set(IngressPhase::Revoke),
            )
            .add_systems(
                Update,
                (drain, ApplyDeferred).chain().in_set(IngressPhase::Drain),
            )
            .add_systems(Update, accept.in_set(IngressPhase::Accept));
    }
}

#[derive(Event)]
struct AcceptedApiCall {
    extension_id: String,
    session_id: u64,
    request: ApiRequest,
    authorization: BridgeAuthorization,
    conformance_enabled: bool,
}

#[derive(Component)]
struct InboundApiCall {
    extension_id: String,
    session_id: u64,
    request: ApiRequest,
}

fn revoke(
    mut revoked: PopulatedMessageReader<BridgeAuthorizationRevoked>,
    subscriptions: Query<(Entity, &crate::Id), With<BridgeSubscription>>,
    pending: Query<(Entity, &crate::Id), With<PendingBridgeEvent>>,
    cached: Query<(Entity, &crate::Id), With<CachedBridgeResponse>>,
    seen: Query<(Entity, &crate::Id), With<SeenBridgeCall>>,
    wakes: Query<(Entity, &crate::Id), With<ConformanceWake>>,
    mut commands: Commands,
) {
    let mut ids = HashSet::new();
    for event in revoked.read() {
        ids.insert(event.0.as_str());
    }
    if ids.is_empty() {
        return;
    }
    for (entity, id) in &subscriptions {
        if ids.contains(id.0.as_str()) {
            commands.entity(entity).despawn();
        }
    }
    for (entity, id) in &pending {
        if ids.contains(id.0.as_str()) {
            commands.entity(entity).despawn();
        }
    }
    for (entity, id) in &cached {
        if ids.contains(id.0.as_str()) {
            commands.entity(entity).despawn();
        }
    }
    for (entity, id) in &seen {
        if ids.contains(id.0.as_str()) {
            commands.entity(entity).despawn();
        }
    }
    for (entity, id) in &wakes {
        if ids.contains(id.0.as_str()) {
            commands.entity(entity).despawn();
        }
    }
}

fn drain(
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    seen: Query<(Entity, &crate::Id, &SeenBridgeCall)>,
    wake: Option<Res<JobWake>>,
    mut fatals: MessageWriter<BridgeFatalReply>,
    mut commands: Commands,
) {
    for _ in 0..MAX_MESSAGES_PER_UPDATE {
        let Some(inbound) = bridge.inbound_rx.try_recv() else {
            break;
        };
        let BridgeInbound {
            extension_id,
            session_id,
            context_id,
            context_kind,
            message,
        } = inbound;
        if !SessionIsCurrent::from((&bridge.sessions, extension_id.as_str(), session_id)).0 {
            continue;
        }
        if !bridge.authorizations.contains_key(&extension_id) {
            fatals.write(BridgeFatalReply {
                extension_id,
                session_id,
                error: ExtensionApiError::from((
                    "unauthorized_extension",
                    "extension association or runtime is no longer authorized",
                )),
            });
            continue;
        }
        for (entity, id, record) in &seen {
            if id.0 == extension_id && record.session_id != session_id {
                commands.entity(entity).despawn();
            }
        }
        if context_id != crate::protocol::BRIDGE_CONTEXT_ID
            || context_kind != crate::protocol::ExtensionContextKind::BridgePage
        {
            fatals.write(BridgeFatalReply {
                extension_id,
                session_id,
                error: ExtensionApiError::from((
                    "invalid_context",
                    "bridge caller context is not authorized",
                )),
            });
            continue;
        }
        match message {
            BridgeClientMessage::ApiRequest(request) => {
                commands.spawn(InboundApiCall {
                    extension_id,
                    session_id,
                    request,
                });
            }
            BridgeClientMessage::Subscribe(subscription) => {
                commands.spawn(PendingSubscribe {
                    extension_id,
                    session_id,
                    subscription,
                });
            }
            BridgeClientMessage::Unsubscribe {
                subscription_id,
                caller_context,
            } => {
                commands.spawn(PendingUnsubscribe {
                    extension_id,
                    subscription_id,
                    caller_context,
                });
            }
            BridgeClientMessage::Ack { sequence } => {
                commands.spawn(PendingAck {
                    extension_id,
                    sequence,
                });
            }
            BridgeClientMessage::Hello(_) => {
                fatals.write(BridgeFatalReply {
                    extension_id,
                    session_id,
                    error: ExtensionApiError::from(("protocol_error", "unexpected bridge message")),
                });
            }
        }
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        break;
    }
}

fn record_and_dispatch(
    trigger: On<AcceptedApiCall>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    mut order_sequence: Single<&mut SequenceCounter<BridgeOrder>>,
    seen: Query<(Entity, &crate::Id, &SeenBridgeCall)>,
    mut commands: Commands,
) {
    let accepted = trigger.event();
    let extension_id = accepted.extension_id.as_str();
    let session_id = accepted.session_id;
    let request_id = accepted.request.request_id.clone();
    if seen.iter().any(|(_, id, record)| {
        id.0 == extension_id && record.session_id == session_id && record.request_id == request_id
    }) {
        let duplicate = BridgeServerMessage::Response(ApiResponse::from((
            request_id,
            ExtensionApiError::from(("duplicate_request", "duplicate bridge request id")),
        )));
        if let Err(error) = <()>::try_from(SessionSend {
            sessions: &bridge.sessions,
            extension_id,
            session_id,
            message: duplicate,
        }) {
            bevy_log::warn!("failed to send extension bridge response: {error}");
        }
        return;
    }
    let mut count = 0;
    let mut oldest: Option<(u64, Entity)> = None;
    for (seen_entity, id, record) in &seen {
        if id.0 == extension_id && record.session_id == session_id {
            count += 1;
            if oldest.is_none_or(|(best, _)| record.order < best) {
                oldest = Some((record.order, seen_entity));
            }
        }
    }
    if count >= MAX_SEEN_REQUESTS
        && let Some((_, old_entity)) = oldest
    {
        commands.entity(old_entity).despawn();
    }
    let order = order_sequence.next;
    order_sequence.next = order_sequence.next.saturating_add(1);
    commands.spawn((
        Name::new("Extension bridge seen request"),
        crate::Id(extension_id.into()),
        SeenBridgeCall {
            session_id,
            request_id,
            order,
        },
    ));
    commands.spawn((
        Name::new("Extension API request"),
        ExtensionCall {
            extension_id: extension_id.to_string(),
            session_id,
            request: accepted.request.clone(),
            authorization: accepted.authorization.clone(),
            conformance_enabled: accepted.conformance_enabled,
            send_to_bridge: true,
        },
    ));
}

fn accept(
    inbound: Populated<(Entity, &InboundApiCall), Added<InboundApiCall>>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    model: Single<&ExtensionModel>,
    env_config: Res<ExtensionEnvConfig>,
    cached: Query<(&crate::Id, &CachedBridgeResponse)>,
    mut fatals: MessageWriter<BridgeFatalReply>,
    mut commands: Commands,
) {
    for (entity, item) in &inbound {
        commands.entity(entity).despawn();
        let extension_id = item.extension_id.as_str();
        let session_id = item.session_id;
        let request = &item.request;
        let request_id = request.request_id.clone();
        let authorization = bridge.authorizations.get(extension_id);
        if let Err(error) = AuthorizedRequest::try_from((
            *model,
            authorization,
            extension_id,
            request,
            env_config.conformance,
        )) {
            let response = BridgeServerMessage::Response(ApiResponse::from((request_id, error)));
            if let Err(error) = <()>::try_from(SessionSend {
                sessions: &bridge.sessions,
                extension_id,
                session_id,
                message: response,
            }) {
                bevy_log::warn!("failed to send extension bridge response: {error}");
            }
            continue;
        }
        let Some(authorization) = authorization else {
            let error = ExtensionApiError::from((
                "unauthorized_extension",
                "extension authorization is unavailable",
            ));
            fatals.write(BridgeFatalReply {
                extension_id: extension_id.to_string(),
                session_id,
                error,
            });
            continue;
        };
        if let Some(response) = cached.iter().find_map(|(id, record)| {
            (id.0 == extension_id && record.request_id == request_id)
                .then(|| serde_json::from_str::<BridgeServerMessage>(&record.frame_json).ok())
                .flatten()
        }) {
            if let Err(error) = <()>::try_from(SessionSend {
                sessions: &bridge.sessions,
                extension_id,
                session_id,
                message: response,
            }) {
                bevy_log::warn!("failed to send cached extension bridge response: {error}");
            }
            continue;
        }
        commands.trigger(AcceptedApiCall {
            extension_id: extension_id.to_string(),
            session_id,
            request: request.clone(),
            authorization: authorization.clone(),
            conformance_enabled: env_config.conformance,
        });
    }
}
