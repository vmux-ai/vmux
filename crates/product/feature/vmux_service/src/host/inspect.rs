use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};
use vmux_ecs::service::{Protocols, Register, Wake};
use vmux_inspect::{
    InspectEntityRequest, InspectEntityResponse, InspectGraphRequest, InspectGraphResponse,
    InspectProbePlugin, InspectProbeUpdateSet, InspectResourceRequest, InspectResourceResponse,
    InspectRuntimesRequest, InspectRuntimesResponse, InspectSnapshotCaptureRequest,
    InspectSnapshotCaptured, InspectSnapshotsListRequest, InspectSnapshotsListed,
    InspectTraceControlRequest, InspectTraceControlResponse, InspectTraceQueryRequest,
    InspectTraceQueryResponse, InspectWorldRequest, InspectWorldResponse, RuntimeIdentity,
};

use super::server::Daemon;
use crate::driver::inspect::{InspectDriver, InspectInbox};

pub(super) struct DaemonInspectPlugin;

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
        if !app.is_plugin_added::<InspectProbePlugin>() {
            app.add_plugins(InspectProbePlugin);
        }
        app.add_systems(Update, register.in_set(Register))
            .add_systems(Update, receive.before(InspectProbeUpdateSet))
            .add_systems(
                Update,
                (
                    reply_world_and_graph,
                    reply_details,
                    reply_trace_and_snapshots,
                )
                    .after(InspectProbeUpdateSet),
            );
    }
}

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

type UnregisteredDaemons<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Wake, &'static mut Protocols),
    (With<Daemon>, Without<InspectInbox>),
>;

fn register(mut daemons: UnregisteredDaemons, mut commands: Commands) {
    for (entity, wake, mut protocols) in &mut daemons {
        let (driver, inbox) = InspectDriver::new(wake.0.clone());
        protocols.0.push(Arc::new(driver));
        commands.entity(entity).insert(inbox);
    }
}

fn receive(
    mut inboxes: Query<&mut InspectInbox, With<Daemon>>,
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
            let correlation_id = input.correlation_id;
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

fn send_reply(
    correlation_id: u64,
    payload: Result<InspectRemoteResponse, String>,
    pending: &mut Query<(Entity, &mut PendingReply)>,
    commands: &mut Commands,
) {
    for (entity, mut slot) in pending.iter_mut() {
        if slot.correlation_id != correlation_id {
            continue;
        }
        if let Some(reply) = slot.reply.take() {
            let outcome = match payload {
                Ok(response) => match serde_json::to_string(&response) {
                    Ok(json) => (Some(json), None),
                    Err(error) => (None, Some(error.to_string())),
                },
                Err(error) => (None, Some(error)),
            };
            let _ = reply.send(outcome);
        }
        commands.entity(entity).try_despawn();
        break;
    }
}

fn reply_world_and_graph(
    mut runtimes: MessageReader<InspectRuntimesResponse>,
    mut graphs: MessageReader<InspectGraphResponse>,
    mut worlds: MessageReader<InspectWorldResponse>,
    mut pending: Query<(Entity, &mut PendingReply)>,
    mut commands: Commands,
) {
    for resp in runtimes.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::Runtimes(resp.runtimes.clone())),
            &mut pending,
            &mut commands,
        );
    }
    for resp in graphs.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::Graph(resp.graph.clone())),
            &mut pending,
            &mut commands,
        );
    }
    for resp in worlds.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::World(resp.page.clone())),
            &mut pending,
            &mut commands,
        );
    }
}

fn reply_details(
    mut entities: MessageReader<InspectEntityResponse>,
    mut resources: MessageReader<InspectResourceResponse>,
    mut pending: Query<(Entity, &mut PendingReply)>,
    mut commands: Commands,
) {
    for resp in entities.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::Entity(resp.detail.clone())),
            &mut pending,
            &mut commands,
        );
    }
    for resp in resources.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::Resource(resp.detail.clone())),
            &mut pending,
            &mut commands,
        );
    }
}

fn reply_trace_and_snapshots(
    mut trace_queries: MessageReader<InspectTraceQueryResponse>,
    mut trace_controls: MessageReader<InspectTraceControlResponse>,
    mut captures: MessageReader<InspectSnapshotCaptured>,
    mut lists: MessageReader<InspectSnapshotsListed>,
    mut pending: Query<(Entity, &mut PendingReply)>,
    mut commands: Commands,
) {
    for resp in trace_queries.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::Trace(resp.page.clone())),
            &mut pending,
            &mut commands,
        );
    }
    for resp in trace_controls.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::TraceControl {
                recording: resp.recording,
            }),
            &mut pending,
            &mut commands,
        );
    }
    for resp in captures.read() {
        send_reply(
            resp.correlation_id,
            resp.result
                .clone()
                .map(InspectRemoteResponse::SnapshotCaptured),
            &mut pending,
            &mut commands,
        );
    }
    for resp in lists.read() {
        send_reply(
            resp.correlation_id,
            Ok(InspectRemoteResponse::SnapshotsList(resp.snapshots.clone())),
            &mut pending,
            &mut commands,
        );
    }
}
