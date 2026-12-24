use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{JobWake, SequenceCounter};

use crate::protocol::{
    ApiRequest, ApiResponse, BridgeClientMessage, BridgeServerMessage, ExtensionApiError,
};

use super::super::access::BridgeAuthorizationRevoked;
use super::super::bridge::{BridgeInbound, ExtensionBridgeServer};
use super::super::method::{ExtensionApiSet, ExtensionRequest};
use super::super::model::ExtensionModel;
use super::policy::AuthorizedRequest;
use super::subscribe::{AckRequest, SubscribeRequest, UnsubscribeRequest};
use super::{
    BridgeFatalReply, BridgeOrder, BridgeSubscription, CachedBridgeResponse, ConformanceWake,
    MAX_MESSAGES_PER_UPDATE, MAX_SEEN_REQUESTS, PendingBridgeEvent, SeenBridgeRequest,
};

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                revoke.run_if(on_message::<BridgeAuthorizationRevoked>),
                ApplyDeferred,
                drain,
                ApplyDeferred,
                accept.run_if(any_with_component::<InboundApiRequest>),
            )
                .chain()
                .in_set(ExtensionApiSet::Ingress),
        );
    }
}

#[derive(Component)]
struct InboundApiRequest {
    extension_id: String,
    session_id: u64,
    request: ApiRequest,
}

fn revoke(
    mut revoked: MessageReader<BridgeAuthorizationRevoked>,
    subscriptions: Query<(Entity, &crate::Id), With<BridgeSubscription>>,
    pending: Query<(Entity, &crate::Id), With<PendingBridgeEvent>>,
    cached: Query<(Entity, &crate::Id), With<CachedBridgeResponse>>,
    seen: Query<(Entity, &crate::Id), With<SeenBridgeRequest>>,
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
    bridge: Option<Single<&ExtensionBridgeServer>>,
    seen: Query<(Entity, &crate::Id, &SeenBridgeRequest)>,
    wake: Option<Res<JobWake>>,
    mut fatals: MessageWriter<BridgeFatalReply>,
    mut commands: Commands,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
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
        if !bridge.sessions.is_current(&extension_id, session_id) {
            continue;
        }
        if !bridge.authorizations.contains_key(&extension_id) {
            fatals.write(BridgeFatalReply {
                extension_id,
                session_id,
                error: ExtensionApiError::new(
                    "unauthorized_extension",
                    "extension association or runtime is no longer authorized",
                ),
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
                error: ExtensionApiError::new(
                    "invalid_context",
                    "bridge caller context is not authorized",
                ),
            });
            continue;
        }
        match message {
            BridgeClientMessage::ApiRequest(request) => {
                commands.spawn(InboundApiRequest {
                    extension_id,
                    session_id,
                    request,
                });
            }
            BridgeClientMessage::Subscribe(subscription) => {
                commands.spawn(SubscribeRequest {
                    extension_id,
                    session_id,
                    subscription,
                });
            }
            BridgeClientMessage::Unsubscribe {
                subscription_id,
                caller_context,
            } => {
                commands.spawn(UnsubscribeRequest {
                    extension_id,
                    subscription_id,
                    caller_context,
                });
            }
            BridgeClientMessage::Ack { sequence } => {
                commands.spawn(AckRequest {
                    extension_id,
                    sequence,
                });
            }
            BridgeClientMessage::Hello(_) => {
                fatals.write(BridgeFatalReply {
                    extension_id,
                    session_id,
                    error: ExtensionApiError::new("protocol_error", "unexpected bridge message"),
                });
            }
        }
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        break;
    }
}

#[derive(SystemParam)]
struct SeenRequestLog<'w, 's> {
    order_sequence: Single<'w, 's, &'static mut SequenceCounter<BridgeOrder>>,
    seen: Query<'w, 's, (Entity, &'static crate::Id, &'static SeenBridgeRequest)>,
    commands: Commands<'w, 's>,
}

impl SeenRequestLog<'_, '_> {
    fn is_duplicate(&self, extension_id: &str, session_id: u64, request_id: &str) -> bool {
        self.seen.iter().any(|(_, id, record)| {
            id.0 == extension_id
                && record.session_id == session_id
                && record.request_id == request_id
        })
    }

    fn record(&mut self, extension_id: &str, session_id: u64, request_id: String) {
        let mut count = 0;
        let mut oldest: Option<(u64, Entity)> = None;
        for (seen_entity, id, record) in &self.seen {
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
            self.commands.entity(old_entity).despawn();
        }
        let order = self.order_sequence.next;
        self.order_sequence.next = self.order_sequence.next.saturating_add(1);
        self.commands.spawn((
            Name::new("Extension bridge seen request"),
            crate::Id(extension_id.into()),
            SeenBridgeRequest {
                session_id,
                request_id,
                order,
            },
        ));
    }
}

fn accept(
    inbound: Query<(Entity, &InboundApiRequest), Added<InboundApiRequest>>,
    bridge: Option<Single<&ExtensionBridgeServer>>,
    model: Single<&ExtensionModel>,
    env_config: Res<super::super::ExtensionEnvConfig>,
    cached: Query<(&crate::Id, &CachedBridgeResponse)>,
    mut seen: SeenRequestLog,
    mut fatals: MessageWriter<BridgeFatalReply>,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
    for (entity, item) in &inbound {
        seen.commands.entity(entity).despawn();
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
            let response = BridgeServerMessage::Response(ApiResponse::failure(request_id, error));
            if let Err(error) = bridge
                .sessions
                .send_to_session(extension_id, session_id, response)
            {
                bevy::log::warn!("failed to send extension bridge response: {error}");
            }
            continue;
        }
        let Some(authorization) = authorization else {
            let error = ExtensionApiError::new(
                "unauthorized_extension",
                "extension authorization is unavailable",
            );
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
            if let Err(error) = bridge
                .sessions
                .send_to_session(extension_id, session_id, response)
            {
                bevy::log::warn!("failed to send cached extension bridge response: {error}");
            }
            continue;
        }
        if seen.is_duplicate(extension_id, session_id, &request_id) {
            let duplicate = BridgeServerMessage::Response(ApiResponse::failure(
                request_id,
                ExtensionApiError::new("duplicate_request", "duplicate bridge request id"),
            ));
            if let Err(error) = bridge
                .sessions
                .send_to_session(extension_id, session_id, duplicate)
            {
                bevy::log::warn!("failed to send extension bridge response: {error}");
            }
            continue;
        }
        seen.record(extension_id, session_id, request_id);
        seen.commands.spawn((
            Name::new("Extension API request"),
            ExtensionRequest {
                extension_id: extension_id.to_string(),
                session_id,
                request: request.clone(),
                authorization: authorization.clone(),
                conformance_enabled: env_config.conformance,
                send_to_bridge: true,
            },
        ));
    }
}
