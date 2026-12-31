use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::inspect::SnapshotDiff;
use vmux_api::protocol::{AgentQueryResult, ClientMessage};
use vmux_inspect::{
    DiffPrepared, EntityResponse, GraphResponse, InspectProbeSet, ResourceResponse,
    RuntimesResponse, SnapshotCaptured, SnapshotsListed, TraceQueryResponse, WorldResponse,
    diff as inspect_diff,
};
use vmux_transport::ServiceRequest;

use super::PendingToolReply;

pub(super) struct ToolAnswerPlugin;

impl Plugin for ToolAnswerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Last,
            (
                runtimes,
                graph,
                world,
                entity,
                resource,
                snapshot_capture,
                snapshot_list,
                diff,
                trace,
            )
                .after(InspectProbeSet::Finish),
        );
    }
}

#[derive(QueryData)]
struct PendingReply {
    entity: Entity,
    reply: &'static PendingToolReply,
}

fn runtimes(
    mut responses: PopulatedMessageReader<RuntimesResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = serde_json::to_string(&resp.runtimes).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn graph(
    mut responses: PopulatedMessageReader<GraphResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = serde_json::to_string(&resp.graph).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn world(
    mut responses: PopulatedMessageReader<WorldResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = serde_json::to_string(&resp.page).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn entity(
    mut responses: PopulatedMessageReader<EntityResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = resp
            .detail
            .as_ref()
            .ok_or_else(|| "entity not found".to_string())
            .and_then(|detail| serde_json::to_string(detail).map_err(|error| error.to_string()));
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn resource(
    mut responses: PopulatedMessageReader<ResourceResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = resp
            .detail
            .as_ref()
            .ok_or_else(|| "resource not found".to_string())
            .and_then(|detail| serde_json::to_string(detail).map_err(|error| error.to_string()));
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn snapshot_capture(
    mut responses: PopulatedMessageReader<SnapshotCaptured>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = resp
            .result
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|summary| serde_json::to_string(summary).map_err(|error| error.to_string()));
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn snapshot_list(
    mut responses: PopulatedMessageReader<SnapshotsListed>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = serde_json::to_string(&resp.snapshots).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn diff(
    mut responses: PopulatedMessageReader<DiffPrepared>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = resp
            .result
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|(before, after)| {
                let result = SnapshotDiff::from(inspect_diff::SnapshotDiffer { before, after });
                serde_json::to_string(&result).map_err(|error| error.to_string())
            });
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}

fn trace(
    mut responses: PopulatedMessageReader<TraceQueryResponse>,
    pending: Query<PendingReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for resp in responses.read() {
        let Some(row) = pending
            .iter()
            .find(|item| item.reply.correlation_id == resp.correlation_id)
        else {
            continue;
        };
        let payload = serde_json::to_string(&resp.page).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((row.reply.request_id, payload)),
        )));
        commands.entity(row.entity).try_despawn();
    }
}
