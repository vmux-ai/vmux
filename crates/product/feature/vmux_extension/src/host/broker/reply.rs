use bevy::prelude::*;
use serde::Deserialize;
use vmux_ecs::SequenceCounter;

use crate::protocol::{ApiResponse, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::{ExtensionBridge, ExtensionBridgeServer};
use super::super::method::{
    ExtensionApiSet, ExtensionMethodAppExt, ExtensionRequest, ExtensionResponse,
};
use super::super::model::ExtensionModel;
use super::{BridgeOrder, CachedBridgeResponse, MAX_CACHED_RESPONSES};

pub(super) struct ReplyPlugin;

impl Plugin for ReplyPlugin {
    fn build(&self, app: &mut App) {
        app.register_extension_method::<ConformanceSnapshotMethod>()
            .add_systems(Update, snapshot.in_set(ExtensionApiSet::Handle))
            .add_systems(Update, reply.in_set(ExtensionApiSet::Reply));
    }
}

#[crate::method("__vmux_conformance.snapshot")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ConformanceSnapshotMethod {}

fn snapshot(
    requests: Query<
        (Entity, &ExtensionRequest, &ConformanceSnapshotMethod),
        Added<ConformanceSnapshotMethod>,
    >,
    model: Single<&ExtensionModel>,
    mut commands: Commands,
) {
    for (entity, pending, _) in &requests {
        let response = if pending.conformance_enabled {
            serde_json::to_value(*model)
                .map_err(|error| ExtensionApiError::new("serialization_failed", error.to_string()))
        } else {
            Err(ExtensionApiError::new(
                "unsupported_api",
                "reserved conformance API is disabled",
            ))
        };
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}

fn reply(
    responses: Query<(Entity, &ExtensionRequest, &ExtensionResponse), Added<ExtensionResponse>>,
    server: Option<Single<&ExtensionBridgeServer>>,
    mut order_sequence: Single<&mut SequenceCounter<BridgeOrder>>,
    cached: Query<(Entity, &crate::Id, &CachedBridgeResponse)>,
    mut commands: Commands,
) {
    let Some(server) = server else {
        return;
    };
    let bridge = ExtensionBridge(&server);
    for (entity, pending, outcome) in &responses {
        if !pending.send_to_bridge {
            continue;
        }
        commands.entity(entity).despawn();
        let request_id = pending.request.request_id.clone();
        let response = match &outcome.0 {
            Ok(result) => BridgeServerMessage::Response(ApiResponse::success(
                request_id.clone(),
                result.clone(),
            )),
            Err(error) => BridgeServerMessage::Response(ApiResponse::failure(
                request_id.clone(),
                error.clone(),
            )),
        };
        let mut count = 0;
        let mut oldest: Option<(u64, Entity)> = None;
        for (cached_entity, id, record) in &cached {
            if id.0 == pending.extension_id {
                count += 1;
                if oldest.is_none_or(|(best, _)| record.order < best) {
                    oldest = Some((record.order, cached_entity));
                }
            }
        }
        if count >= MAX_CACHED_RESPONSES
            && let Some((_, old_entity)) = oldest
        {
            commands.entity(old_entity).despawn();
        }
        let order = vmux_ecs::SequenceCounterMut(&mut order_sequence).next();
        if let Ok(frame_json) = serde_json::to_string(&response) {
            commands.spawn((
                Name::new("Extension bridge cached response"),
                crate::Id(pending.extension_id.clone()),
                CachedBridgeResponse {
                    request_id,
                    frame_json,
                    order,
                },
            ));
        }
        if let Err(error) =
            bridge.send_to_session(&pending.extension_id, pending.session_id, response)
        {
            bevy::log::warn!("failed to send extension bridge response: {error}");
        }
    }
}
