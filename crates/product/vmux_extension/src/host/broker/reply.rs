use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_ecs::SequenceCounter;

use crate::protocol::{ApiResponse, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::{ExtensionBridgeServer, SessionSend};
use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::ExtensionModel;
use super::{BridgeOrder, CachedBridgeResponse, MAX_CACHED_RESPONSES};

pub(super) struct ReplyPlugin;

impl Plugin for ReplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtensionMethodPlugin::<ConformanceSnapshotMethod>::default())
            .add_systems(
                Update,
                snapshot
                    .pipe(apply_responses)
                    .in_set(ExtensionApiSet::Handle)
                    .run_if(any_with_component::<ConformanceSnapshotMethod>),
            )
            .add_systems(
                Update,
                reply
                    .in_set(ExtensionApiSet::Reply)
                    .run_if(any_with_component::<ExtensionResponse>),
            );
    }
}

#[crate::method("__vmux_conformance.snapshot")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ConformanceSnapshotMethod {}

fn snapshot(
    requests: Query<
        (Entity, &ExtensionCall, &ConformanceSnapshotMethod),
        Added<ConformanceSnapshotMethod>,
    >,
    model: Single<&ExtensionModel>,
) -> Vec<(Entity, Result<serde_json::Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, _) in &requests {
        let response = if pending.conformance_enabled {
            serde_json::to_value(*model).map_err(|error| {
                ExtensionApiError::from(("serialization_failed", error.to_string()))
            })
        } else {
            Err(ExtensionApiError::from((
                "unsupported_api",
                "reserved conformance API is disabled",
            )))
        };
        outcomes.push((entity, response));
    }
    outcomes
}

fn apply_responses(
    In(outcomes): In<Vec<(Entity, Result<serde_json::Value, ExtensionApiError>)>>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}

fn reply(
    responses: Populated<(Entity, &ExtensionCall, &ExtensionResponse), Added<ExtensionResponse>>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    mut order_sequence: Single<&mut SequenceCounter<BridgeOrder>>,
    cached: Query<(Entity, &crate::Id, &CachedBridgeResponse)>,
    mut commands: Commands,
) {
    for (entity, pending, outcome) in &responses {
        if !pending.send_to_bridge {
            continue;
        }
        commands.entity(entity).despawn();
        let request_id = pending.request.request_id.clone();
        let response = match &outcome.0 {
            Ok(result) => BridgeServerMessage::Response(ApiResponse::from((
                request_id.clone(),
                result.clone(),
            ))),
            Err(error) => BridgeServerMessage::Response(ApiResponse::from((
                request_id.clone(),
                error.clone(),
            ))),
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
        let order = {
            let c = &mut order_sequence;
            let value = c.next;
            c.next = c.next.saturating_add(1);
            value
        };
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
        if let Err(error) = <()>::try_from(SessionSend {
            sessions: &bridge.sessions,
            extension_id: &pending.extension_id,
            session_id: pending.session_id,
            message: response,
        }) {
            bevy_log::warn!("failed to send extension bridge response: {error}");
        }
    }
}
