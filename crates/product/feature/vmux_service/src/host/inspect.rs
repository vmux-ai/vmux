use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use tokio::sync::{mpsc, oneshot};
use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_contract::service::Protocols;
use vmux_inspect::{
    InspectEntityRequest, InspectEntityResponse, InspectGraphRequest, InspectGraphResponse,
    InspectProbePlugin, InspectProbeUpdateSet, InspectResourceRequest, InspectResourceResponse,
    InspectRuntimesRequest, InspectRuntimesResponse, InspectSnapshotCaptureRequest,
    InspectSnapshotCaptured, InspectSnapshotsListRequest, InspectSnapshotsListed,
    InspectTraceControlRequest, InspectTraceControlResponse, InspectTraceQueryRequest,
    InspectTraceQueryResponse, InspectWorldRequest, InspectWorldResponse, RuntimeIdentity,
};
use vmux_transport::service::{ServiceProtocolConnection, ServiceProtocolHandle};
use vmux_transport::{Register, Wake};

use super::server::Daemon;

pub(super) struct DaemonInspectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ReplyPhase {
    Collect,
    Deliver,
}

impl Plugin for DaemonInspectPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&RuntimeIdentity>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Service runtime"),
                RuntimeIdentity::local_service(),
            ));
        }
        app.add_plugins(InspectProbePlugin)
            .init_resource::<InspectCorrelationSeq>()
            .add_message::<InspectReply>()
            .configure_sets(
                Update,
                (ReplyPhase::Collect, ReplyPhase::Deliver)
                    .chain()
                    .after(InspectProbeUpdateSet),
            )
            .add_systems(Update, register.in_set(Register))
            .add_systems(Update, receive.before(InspectProbeUpdateSet))
            .add_systems(
                Update,
                (
                    reply_runtimes,
                    reply_graph,
                    reply_world,
                    reply_details,
                    reply_trace,
                    reply_snapshots,
                )
                    .in_set(ReplyPhase::Collect),
            )
            .add_systems(Update, deliver_replies.in_set(ReplyPhase::Deliver));
    }
}

struct InspectInput {
    payload_json: String,
    reply: oneshot::Sender<(Option<String>, Option<String>)>,
}

#[derive(Component)]
struct InspectInbox(mpsc::Receiver<InspectInput>);

#[derive(Clone)]
struct InspectDriver {
    tx: mpsc::Sender<InspectInput>,
    wake: mpsc::UnboundedSender<()>,
}

impl InspectDriver {
    fn new(wake: mpsc::UnboundedSender<()>) -> (Self, InspectInbox) {
        let (tx, rx) = mpsc::channel(32);
        (Self { tx, wake }, InspectInbox(rx))
    }
}

impl From<InspectDriver> for ServiceProtocolHandle {
    fn from(driver: InspectDriver) -> Self {
        Self::new(move |local, outbound| {
            let connection = Arc::new(InspectConnection {
                local: local.is_some(),
                driver: driver.clone(),
                outbound,
            });
            ServiceProtocolConnection::stateless(move |message| {
                let conn = Arc::clone(&connection);
                Box::pin(async move { conn.dispatch(message).await })
            })
        })
    }
}

struct InspectConnection {
    local: bool,
    driver: InspectDriver,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl InspectConnection {
    async fn dispatch(&self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
            ClientMessage::InspectRequest {
                correlation_id,
                payload_json,
            } => {
                if !self.local {
                    let _ = self.outbound.send(ServiceMessage::InspectResponse {
                        correlation_id,
                        payload_json: None,
                        error: Some("service inspection requires local IPC".to_string()),
                    });
                    return Ok(());
                }
                let (reply, result) = oneshot::channel();
                let input = InspectInput {
                    payload_json,
                    reply,
                };
                if self.driver.tx.send(input).await.is_ok() {
                    let _ = self.driver.wake.send(());
                    if let Ok((payload_json, error)) = result.await {
                        let _ = self.outbound.send(ServiceMessage::InspectResponse {
                            correlation_id,
                            payload_json,
                            error,
                        });
                    }
                } else {
                    let _ = self.outbound.send(ServiceMessage::InspectResponse {
                        correlation_id,
                        payload_json: None,
                        error: Some("service inspect queue unavailable".to_string()),
                    });
                }
            }
            other => return Err(other),
        }
        Ok(())
    }
}

#[derive(Resource, Default)]
struct InspectCorrelationSeq(u64);

#[derive(Component)]
struct PendingReply {
    correlation_id: u64,
    reply: Option<oneshot::Sender<(Option<String>, Option<String>)>>,
}

#[derive(bevy_ecs::system::SystemParam)]
struct ProbeWriters<'w> {
    runtimes: MessageWriter<'w, InspectRuntimesRequest>,
    graphs: MessageWriter<'w, InspectGraphRequest>,
    worlds: MessageWriter<'w, InspectWorldRequest>,
    entities: MessageWriter<'w, InspectEntityRequest>,
    resources: MessageWriter<'w, InspectResourceRequest>,
    trace_queries: MessageWriter<'w, InspectTraceQueryRequest>,
    trace_controls: MessageWriter<'w, InspectTraceControlRequest>,
    captures: MessageWriter<'w, InspectSnapshotCaptureRequest>,
    lists: MessageWriter<'w, InspectSnapshotsListRequest>,
}

fn register(
    mut daemons: Populated<(Entity, &Wake, &mut Protocols), (With<Daemon>, Without<InspectInbox>)>,
    mut commands: Commands,
) {
    for (entity, wake, mut protocols) in &mut daemons {
        let (driver, inbox) = InspectDriver::new(wake.0.clone());
        protocols.0.push(ServiceProtocolHandle::from(driver));
        commands.entity(entity).insert(inbox);
    }
}

fn receive(
    mut inboxes: Populated<&mut InspectInbox, With<Daemon>>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut writers: ProbeWriters,
    mut commands: Commands,
) {
    for mut inbox in &mut inboxes {
        while let Ok(input) = inbox.0.try_recv() {
            let parsed = serde_json::from_str::<InspectRemoteRequest>(&input.payload_json);
            let request = match parsed {
                Ok(request) => request,
                Err(error) => {
                    let _ = input.reply.send((None, Some(error.to_string())));
                    continue;
                }
            };
            seq.0 = seq.0.wrapping_add(1).max(1);
            let correlation_id = seq.0;
            commands.spawn(PendingReply {
                correlation_id,
                reply: Some(input.reply),
            });
            match request {
                InspectRemoteRequest::Runtimes => {
                    writers
                        .runtimes
                        .write(InspectRuntimesRequest { correlation_id });
                }
                InspectRemoteRequest::Graph => {
                    writers.graphs.write(InspectGraphRequest { correlation_id });
                }
                InspectRemoteRequest::World(query) => {
                    writers.worlds.write(InspectWorldRequest {
                        correlation_id,
                        query,
                    });
                }
                InspectRemoteRequest::Entity(entity) => {
                    writers.entities.write(InspectEntityRequest {
                        correlation_id,
                        entity,
                    });
                }
                InspectRemoteRequest::Resource(name) => {
                    writers.resources.write(InspectResourceRequest {
                        correlation_id,
                        name,
                    });
                }
                InspectRemoteRequest::Trace(query) => {
                    writers.trace_queries.write(InspectTraceQueryRequest {
                        correlation_id,
                        query,
                    });
                }
                InspectRemoteRequest::TraceControl { recording, clear } => {
                    writers.trace_controls.write(InspectTraceControlRequest {
                        correlation_id,
                        recording,
                        clear,
                    });
                }
                InspectRemoteRequest::SnapshotCapture(label) => {
                    writers.captures.write(InspectSnapshotCaptureRequest {
                        correlation_id,
                        label,
                    });
                }
                InspectRemoteRequest::SnapshotsList => {
                    writers
                        .lists
                        .write(InspectSnapshotsListRequest { correlation_id });
                }
            }
        }
    }
}

#[derive(Message)]
struct InspectReply {
    correlation_id: u64,
    payload: Result<InspectRemoteResponse, String>,
}

fn reply_runtimes(
    mut runtimes: PopulatedMessageReader<InspectRuntimesResponse>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in runtimes.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::Runtimes(resp.runtimes.clone())),
        });
    }
}

fn reply_graph(
    mut graphs: PopulatedMessageReader<InspectGraphResponse>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in graphs.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::Graph(resp.graph.clone())),
        });
    }
}

fn reply_world(
    mut worlds: PopulatedMessageReader<InspectWorldResponse>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in worlds.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::World(resp.page.clone())),
        });
    }
}

fn reply_details(
    mut entities: MessageReader<InspectEntityResponse>,
    mut resources: MessageReader<InspectResourceResponse>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in entities.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::Entity(resp.detail.clone())),
        });
    }
    for resp in resources.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::Resource(resp.detail.clone())),
        });
    }
}

fn reply_trace(
    mut trace_queries: MessageReader<InspectTraceQueryResponse>,
    mut trace_controls: MessageReader<InspectTraceControlResponse>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in trace_queries.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::Trace(resp.page.clone())),
        });
    }
    for resp in trace_controls.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::TraceControl {
                recording: resp.recording,
            }),
        });
    }
}

fn reply_snapshots(
    mut captures: MessageReader<InspectSnapshotCaptured>,
    mut lists: MessageReader<InspectSnapshotsListed>,
    mut replies: MessageWriter<InspectReply>,
) {
    for resp in captures.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: resp
                .result
                .clone()
                .map(InspectRemoteResponse::SnapshotCaptured),
        });
    }
    for resp in lists.read() {
        replies.write(InspectReply {
            correlation_id: resp.correlation_id,
            payload: Ok(InspectRemoteResponse::SnapshotsList(resp.snapshots.clone())),
        });
    }
}

fn deliver_replies(
    mut replies: PopulatedMessageReader<InspectReply>,
    mut pending: Query<(Entity, &mut PendingReply)>,
    mut commands: Commands,
) {
    for incoming in replies.read() {
        for (entity, mut slot) in &mut pending {
            if slot.correlation_id != incoming.correlation_id {
                continue;
            }
            if let Some(reply) = slot.reply.take() {
                let outcome = match &incoming.payload {
                    Ok(response) => match serde_json::to_string(response) {
                        Ok(json) => (Some(json), None),
                        Err(error) => (None, Some(error.to_string())),
                    },
                    Err(error) => (None, Some(error.clone())),
                };
                let _ = reply.send(outcome);
            }
            commands.entity(entity).try_despawn();
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn concurrent_client_requests_with_identical_correlation_ids_do_not_misroute() {
        let mut app = App::new();
        app.add_plugins(DaemonInspectPlugin);
        let (tx, rx) = mpsc::channel(8);
        app.world_mut().spawn((Daemon, InspectInbox(rx)));

        let (reply_a, recv_a) = oneshot::channel();
        let (reply_b, recv_b) = oneshot::channel();
        tx.send(InspectInput {
            payload_json: serde_json::to_string(&InspectRemoteRequest::Runtimes).unwrap(),
            reply: reply_a,
        })
        .await
        .unwrap();
        tx.send(InspectInput {
            payload_json: serde_json::to_string(&InspectRemoteRequest::Graph).unwrap(),
            reply: reply_b,
        })
        .await
        .unwrap();

        app.update();

        let (payload_a, error_a) = recv_a.await.expect("client A reply");
        let (payload_b, error_b) = recv_b.await.expect("client B reply");
        assert!(error_a.is_none());
        assert!(error_b.is_none());
        let resp_a: InspectRemoteResponse =
            serde_json::from_str(&payload_a.expect("payload A")).unwrap();
        let resp_b: InspectRemoteResponse =
            serde_json::from_str(&payload_b.expect("payload B")).unwrap();
        assert!(matches!(resp_a, InspectRemoteResponse::Runtimes(_)));
        assert!(matches!(resp_b, InspectRemoteResponse::Graph(_)));
    }
}
