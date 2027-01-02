use std::path::PathBuf;

use bevy_app::{App, AppExit, Last, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    PluginGraphSnapshot, RuntimeKind, RuntimeTargetRow, SnapshotData, TracePage, TraceQuery,
};
use vmux_ecs::cli::CliWake;
use vmux_inspect::{
    DiffPrepareRequest, DiffPrepared, GraphRequest, GraphResponse, PostMortemArchive,
    RuntimeIdentity, RuntimesRequest, RuntimesResponse, SnapshotCaptureRequest, SnapshotCaptured,
    TraceQueryRequest, TraceQueryResponse,
};

use super::{CliExitRequest, CliExitSet};

const POST_MORTEM_CORRELATION_ID: u64 = 0x504d_0001;

#[derive(Component)]
pub struct CliPostMortem(pub PathBuf);

pub(super) struct PostMortemPlugin;

impl Plugin for PostMortemPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RuntimesRequest>()
            .add_message::<RuntimesResponse>()
            .add_message::<GraphRequest>()
            .add_message::<GraphResponse>()
            .add_message::<SnapshotCaptureRequest>()
            .add_message::<SnapshotCaptured>()
            .add_message::<TraceQueryRequest>()
            .add_message::<TraceQueryResponse>()
            .add_message::<DiffPrepareRequest>()
            .add_message::<DiffPrepared>()
            .configure_sets(
                PostUpdate,
                (
                    PostMortemSet::CollectDiff,
                    PostMortemSet::CollectPrimary,
                    PostMortemSet::Advance,
                )
                    .chain(),
            )
            .add_systems(PreUpdate, send_primary_requests)
            .add_systems(
                PostUpdate,
                (
                    collect_diff.in_set(PostMortemSet::CollectDiff),
                    (collect_runtime_and_graph, collect_trace_and_snapshot)
                        .in_set(PostMortemSet::CollectPrimary),
                    advance_after_primary.in_set(PostMortemSet::Advance),
                ),
            )
            .add_systems(
                Last,
                (
                    start_capture.in_set(CliExitSet::Dispatch),
                    finish_capture.after(CliExitSet::Dispatch),
                ),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PostMortemSet {
    CollectDiff,
    CollectPrimary,
    Advance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PostMortemPhase {
    RequestPrimary,
    CollectingPrimary,
    CollectingDiff,
    ReadyToWrite,
}

#[derive(Component)]
struct PostMortemCapture {
    path: PathBuf,
    exit: AppExit,
    correlation_id: u64,
    phase: PostMortemPhase,
    runtime: Option<RuntimeTargetRow>,
    graph: Option<PluginGraphSnapshot>,
    trace: Option<TracePage>,
    snapshot_id: Option<String>,
    snapshot: Option<SnapshotData>,
}

fn start_capture(
    mut exit_requests: MessageReader<CliExitRequest>,
    targets: Query<(Entity, &CliPostMortem)>,
    active: Query<(), With<PostMortemCapture>>,
    mut exits: MessageWriter<AppExit>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    let Some(request) = exit_requests.read().next().cloned() else {
        return;
    };
    if let Some((entity, target)) = targets.iter().next() {
        commands
            .entity(entity)
            .remove::<CliPostMortem>()
            .insert(PostMortemCapture {
                path: target.0.clone(),
                exit: request.0,
                correlation_id: POST_MORTEM_CORRELATION_ID,
                phase: PostMortemPhase::RequestPrimary,
                runtime: None,
                graph: None,
                trace: None,
                snapshot_id: None,
                snapshot: None,
            });
        if let Some(wake) = wake {
            wake.0.unpark();
        }
        return;
    }
    if active.is_empty() {
        exits.write(request.0);
    }
}

fn send_primary_requests(
    mut captures: Query<&mut PostMortemCapture>,
    mut runtime_reqs: MessageWriter<RuntimesRequest>,
    mut graph_reqs: MessageWriter<GraphRequest>,
    mut snapshot_reqs: MessageWriter<SnapshotCaptureRequest>,
    mut trace_reqs: MessageWriter<TraceQueryRequest>,
) {
    for mut capture in &mut captures {
        if capture.phase != PostMortemPhase::RequestPrimary {
            continue;
        }
        let correlation_id = capture.correlation_id;
        runtime_reqs.write(RuntimesRequest { correlation_id });
        graph_reqs.write(GraphRequest { correlation_id });
        snapshot_reqs.write(SnapshotCaptureRequest {
            correlation_id,
            label: Some("postmortem".to_string()),
        });
        trace_reqs.write(TraceQueryRequest {
            correlation_id,
            query: TraceQuery::default(),
        });
        capture.phase = PostMortemPhase::CollectingPrimary;
    }
}

fn collect_runtime_and_graph(
    mut captures: Query<&mut PostMortemCapture>,
    mut runtimes: MessageReader<RuntimesResponse>,
    mut graphs: MessageReader<GraphResponse>,
) {
    let runtime_responses: Vec<_> = runtimes.read().cloned().collect();
    let graph_responses: Vec<_> = graphs.read().cloned().collect();
    for mut capture in &mut captures {
        if capture.phase != PostMortemPhase::CollectingPrimary {
            continue;
        }
        if let Some(row) = runtime_responses
            .iter()
            .find(|resp| resp.correlation_id == capture.correlation_id)
            .and_then(|resp| resp.runtimes.first())
        {
            capture.runtime = Some(row.clone());
        }
        if let Some(resp) = graph_responses
            .iter()
            .find(|resp| resp.correlation_id == capture.correlation_id)
        {
            capture.graph = Some(resp.graph.clone());
        }
    }
}

fn collect_trace_and_snapshot(
    mut captures: Query<&mut PostMortemCapture>,
    mut traces: MessageReader<TraceQueryResponse>,
    mut snapshots: MessageReader<SnapshotCaptured>,
) {
    let trace_responses: Vec<_> = traces.read().cloned().collect();
    let snapshot_responses: Vec<_> = snapshots.read().cloned().collect();
    for mut capture in &mut captures {
        if capture.phase != PostMortemPhase::CollectingPrimary {
            continue;
        }
        if let Some(resp) = trace_responses
            .iter()
            .find(|resp| resp.correlation_id == capture.correlation_id)
        {
            capture.trace = Some(resp.page.clone());
        }
        if let Some(summary) = snapshot_responses
            .iter()
            .find(|resp| resp.correlation_id == capture.correlation_id)
            .and_then(|resp| resp.result.as_ref().ok())
        {
            capture.snapshot_id = Some(summary.id.clone());
        }
    }
}

fn advance_after_primary(
    mut captures: Query<&mut PostMortemCapture>,
    mut diff_reqs: MessageWriter<DiffPrepareRequest>,
    wake: Option<Res<CliWake>>,
) {
    let mut needs_wake = false;
    for mut capture in &mut captures {
        if capture.phase != PostMortemPhase::CollectingPrimary {
            continue;
        }
        if let Some(id) = capture.snapshot_id.clone() {
            diff_reqs.write(DiffPrepareRequest {
                correlation_id: capture.correlation_id,
                before_id: id.clone(),
                after_id: Some(id),
                live: false,
            });
            capture.phase = PostMortemPhase::CollectingDiff;
            needs_wake = true;
        } else {
            capture.phase = PostMortemPhase::ReadyToWrite;
        }
    }
    if needs_wake && let Some(wake) = wake {
        wake.0.unpark();
    }
}

fn collect_diff(
    mut captures: Query<&mut PostMortemCapture>,
    mut diffs: MessageReader<DiffPrepared>,
) {
    let diff_responses: Vec<_> = diffs.read().cloned().collect();
    for mut capture in &mut captures {
        if capture.phase != PostMortemPhase::CollectingDiff {
            continue;
        }
        if let Some(before) = diff_responses
            .iter()
            .find(|resp| resp.correlation_id == capture.correlation_id)
            .and_then(|resp| resp.result.as_ref().ok())
            .map(|(before, _)| (**before).clone())
        {
            capture.snapshot = Some(before);
        }
        capture.phase = PostMortemPhase::ReadyToWrite;
    }
}

fn finish_capture(
    captures: Query<(Entity, &PostMortemCapture)>,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    for (entity, capture) in &captures {
        if capture.phase != PostMortemPhase::ReadyToWrite {
            continue;
        }
        let runtime = capture
            .runtime
            .clone()
            .unwrap_or_else(|| RuntimeTargetRow::from(&RuntimeIdentity::from(RuntimeKind::Cli)));
        let graph = capture.graph.clone().unwrap_or_default();
        let snapshot = capture.snapshot.clone().unwrap_or_default();
        let trace = capture.trace.clone().unwrap_or_default();
        let archive = PostMortemArchive::from((runtime, graph, snapshot, trace));
        if let Ok(bytes) = Vec::<u8>::try_from(&archive) {
            let _ = vmux_path::AtomicPublication::from((
                capture.path.as_ref(),
                bytes.as_ref(),
                vmux_path::SecurePath::PRIVATE_FILE_MODE,
            ))
            .result;
        }
        exits.write(capture.exit.clone());
        commands.entity(entity).remove::<PostMortemCapture>();
    }
}
