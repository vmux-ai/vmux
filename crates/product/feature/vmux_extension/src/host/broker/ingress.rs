use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, SequenceCounter};

use crate::protocol::BridgeClientMessage;

use super::super::access::{AccessSet, BridgeAuthorizationRevoked};
use super::super::bridge::{BridgeInbound, ExtensionBridge, ExtensionBridgeServer};
use super::super::capability::CapabilityMatrix;
use super::super::model::ExtensionModel;
use super::super::windows::VirtualWindows;
use super::super::{DrainBridgeSet, SyncWindowsSet};
use super::subscribe::ConformanceWakeScheduler;
use super::{
    BridgeOrder, BridgeSubscription, BrokerRecords, CachedBridgeResponse, ConformanceWake,
    PendingBridgeEvent, SeenBridgeRequest,
};

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                revoke_bridge_state,
                bevy_ecs::schedule::ApplyDeferred,
                drain_bridge_requests,
                bevy_ecs::schedule::ApplyDeferred,
            )
                .chain()
                .in_set(DrainBridgeSet)
                .after(AccessSet)
                .after(SyncWindowsSet),
        );
    }
}

fn revoke_bridge_state(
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

fn drain_bridge_requests(
    server: Option<Single<&ExtensionBridgeServer>>,
    broker: Single<(
        &mut SequenceCounter<BridgeOrder>,
        &CapabilityMatrix,
        Option<&mut ConformanceWakeScheduler>,
    )>,
    model: Single<&ExtensionModel>,
    wake: Option<Res<JobWake>>,
    mut virtual_windows: VirtualWindows,
    mut records: BrokerRecords,
) {
    let Some(server) = server else {
        return;
    };
    let (mut order_sequence, matrix, mut wake_timer) = broker.into_inner();
    let bridge = ExtensionBridge(&server);
    for _ in 0..BridgeOrder::MAX_MESSAGES_PER_UPDATE {
        let Ok(inbound) = bridge.try_recv() else {
            break;
        };
        let BridgeInbound {
            extension_id,
            session_id,
            context_id,
            context_kind,
            message,
        } = inbound;
        if !bridge.is_current_session(&extension_id, session_id) {
            continue;
        }
        if bridge.authorization(&extension_id).is_none() {
            BrokerRecords::send_fatal_to_session(
                &server,
                &extension_id,
                session_id,
                "unauthorized_extension",
                "extension association or runtime is no longer authorized",
            );
            continue;
        }
        records.prune_stale_sessions(&extension_id, session_id);
        if context_id != crate::protocol::BRIDGE_CONTEXT_ID
            || context_kind != crate::protocol::ExtensionContextKind::BridgePage
        {
            BrokerRecords::send_fatal_to_session(
                &server,
                &extension_id,
                session_id,
                "invalid_context",
                "bridge caller context is not authorized",
            );
            continue;
        }
        match message {
            BridgeClientMessage::ApiRequest(request) => {
                records.handle_api_request(
                    &server,
                    (&extension_id, session_id),
                    request,
                    (&model, matrix),
                    &mut order_sequence,
                    &mut virtual_windows,
                );
            }
            BridgeClientMessage::Subscribe(subscription) => {
                records.handle_subscribe(
                    &server,
                    (&extension_id, session_id),
                    subscription,
                    &model,
                    wake_timer.as_deref_mut(),
                    wake.as_deref(),
                );
            }
            BridgeClientMessage::Unsubscribe {
                subscription_id,
                caller_context,
            } => {
                if let Ok(caller) =
                    BrokerRecords::validate_caller_context(&extension_id, &caller_context, &model)
                {
                    records.remove_subscription(
                        &extension_id,
                        &subscription_id,
                        caller.context_id(),
                    );
                }
            }
            BridgeClientMessage::Ack { sequence } => {
                records.acknowledge_event(&extension_id, sequence);
            }
            BridgeClientMessage::Hello(_) => BrokerRecords::send_fatal_to_session(
                &server,
                &extension_id,
                session_id,
                "protocol_error",
                "unexpected bridge message",
            ),
        }
        vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
        break;
    }
}
