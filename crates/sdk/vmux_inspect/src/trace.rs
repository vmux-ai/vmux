use std::collections::VecDeque;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{TraceBoundary, TraceEntry, TracePage, TraceQuery};
use vmux_ecs::{Operation, UnixMillis};

use crate::detail::short_type_name;
use crate::redaction::RedactionRegistry;
use crate::{InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription};

pub const MAX_TRACE_ENTRIES: usize = 2_048;
pub const MAX_TRACE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SUMMARY_BYTES: usize = 512;

pub struct TraceTapPlugin;

impl Plugin for TraceTapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TraceSession>()
            .init_resource::<TraceRing>()
            .add_message::<TraceRecordRequest>()
            .add_message::<TraceAuditRequest>()
            .add_message::<InspectTraceControlRequest>()
            .add_message::<InspectTraceControlResponse>()
            .add_message::<InspectTraceQueryRequest>()
            .add_message::<InspectTraceQueryResponse>()
            .add_systems(
                Update,
                (
                    handle_control,
                    ingest_records,
                    tap_operations,
                    handle_queries,
                )
                    .chain()
                    .in_set(InspectProbeUpdateSet),
            )
            .add_systems(
                Last,
                (ingest_audits, project_traces)
                    .chain()
                    .in_set(InspectProbeSet::Collect),
            );
    }
}

#[derive(Resource, Clone, Debug, Default)]
pub struct TraceSession {
    pub recording: bool,
    pub next_sequence: u64,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct TraceRing {
    pub entries: VecDeque<TraceEntry>,
    pub ring_bytes: u64,
    pub total_recorded: u64,
    pub dropped_count: u64,
}

fn push_ring(ring: &mut TraceRing, entry: TraceEntry) {
    let entry_bytes = estimate_entry_bytes(&entry);
    ring.ring_bytes = ring.ring_bytes.saturating_add(entry_bytes);
    ring.total_recorded = ring.total_recorded.saturating_add(1);
    ring.entries.push_back(entry);
    while ring.entries.len() > MAX_TRACE_ENTRIES || ring.ring_bytes > MAX_TRACE_BYTES {
        let Some(evicted) = ring.entries.pop_front() else {
            break;
        };
        ring.ring_bytes = ring
            .ring_bytes
            .saturating_sub(estimate_entry_bytes(&evicted));
        ring.dropped_count = ring.dropped_count.saturating_add(1);
    }
}

fn clear_ring(ring: &mut TraceRing) {
    ring.entries.clear();
    ring.ring_bytes = 0;
    ring.dropped_count = 0;
}

pub(crate) fn query_trace_ring(
    ring: &TraceRing,
    session: &TraceSession,
    filter: &TraceQuery,
) -> TracePage {
    let needle = filter.search.trim().to_ascii_lowercase();
    let limit = filter.effective_limit();
    let mut matched = Vec::new();
    for entry in ring.entries.iter().rev() {
        if let Some(boundary) = filter.boundary
            && entry.boundary != boundary
        {
            continue;
        }
        if let Some(entity) = filter.entity
            && entry.entity != Some(entity)
        {
            continue;
        }
        if let Some(from_seq) = filter.from_seq
            && entry.sequence < from_seq
        {
            continue;
        }
        if let Some(to_seq) = filter.to_seq
            && entry.sequence > to_seq
        {
            continue;
        }
        if !needle.is_empty()
            && !entry.type_name.to_ascii_lowercase().contains(&needle)
            && !entry.short_name.to_ascii_lowercase().contains(&needle)
            && !entry.summary.to_ascii_lowercase().contains(&needle)
            && !entry.producer.to_ascii_lowercase().contains(&needle)
            && !entry.consumer.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        matched.push(entry.clone());
        if matched.len() >= limit {
            break;
        }
    }
    TracePage {
        recording: session.recording,
        total_recorded: ring.total_recorded,
        dropped_count: ring.dropped_count,
        ring_bytes: ring.ring_bytes,
        entries: matched,
    }
}

fn estimate_entry_bytes(entry: &TraceEntry) -> u64 {
    (entry.type_name.len()
        + entry.short_name.len()
        + entry.summary.len()
        + entry.producer.len()
        + entry.consumer.len()
        + 96) as u64
}

#[derive(Message, Clone, Debug)]
pub struct TraceRecordRequest {
    pub boundary: TraceBoundary,
    pub type_name: String,
    pub summary: String,
    pub entity: Option<u64>,
    pub correlation_id: Option<u64>,
    pub producer: String,
    pub consumer: String,
    pub byte_size: u64,
}

#[derive(Message, Clone, Debug)]
pub struct TraceAuditRequest(pub TraceRecordRequest);

#[derive(Message, Clone, Debug)]
pub struct InspectTraceControlRequest {
    pub correlation_id: u64,
    pub recording: Option<bool>,
    pub clear: bool,
}

#[derive(Message, Clone, Debug)]
pub struct InspectTraceControlResponse {
    pub correlation_id: u64,
    pub recording: bool,
}

#[derive(Message, Clone, Debug)]
pub struct InspectTraceQueryRequest {
    pub correlation_id: u64,
    pub query: TraceQuery,
}

#[derive(Message, Clone, Debug)]
pub struct InspectTraceQueryResponse {
    pub correlation_id: u64,
    pub page: TracePage,
}

fn handle_control(
    mut requests: MessageReader<InspectTraceControlRequest>,
    mut session: ResMut<TraceSession>,
    mut ring: ResMut<TraceRing>,
    mut responses: MessageWriter<InspectTraceControlResponse>,
) {
    for req in requests.read() {
        if let Some(recording) = req.recording {
            session.recording = recording;
        }
        if req.clear {
            clear_ring(&mut ring);
        }
        responses.write(InspectTraceControlResponse {
            correlation_id: req.correlation_id,
            recording: session.recording,
        });
    }
}

fn ingest_records(
    mut requests: MessageReader<TraceRecordRequest>,
    mut session: ResMut<TraceSession>,
    mut ring: ResMut<TraceRing>,
    redaction: Res<RedactionRegistry>,
) {
    if !session.recording {
        requests.clear();
        return;
    }
    let now = UnixMillis::now().0;
    for req in requests.read() {
        record_entry(&mut session, &mut ring, &redaction, now, req);
    }
}

fn ingest_audits(
    mut requests: MessageReader<TraceAuditRequest>,
    mut session: ResMut<TraceSession>,
    mut ring: ResMut<TraceRing>,
    redaction: Res<RedactionRegistry>,
) {
    let now = UnixMillis::now().0;
    for req in requests.read() {
        record_entry(&mut session, &mut ring, &redaction, now, &req.0);
    }
}

fn tap_operations(
    changed: Query<(Entity, &Operation, Option<&Name>), Changed<Operation>>,
    mut session: ResMut<TraceSession>,
    mut ring: ResMut<TraceRing>,
    redaction: Res<RedactionRegistry>,
) {
    if !session.recording {
        return;
    }
    let now = UnixMillis::now().0;
    for (entity, operation, name) in &changed {
        let label = name.map(|n| n.as_str()).unwrap_or("Operation").to_string();
        let req = TraceRecordRequest {
            boundary: TraceBoundary::ProcessJob,
            type_name: std::any::type_name::<Operation>().to_string(),
            summary: format!("{label}: {operation:?}"),
            entity: Some(entity.to_bits()),
            correlation_id: None,
            producer: "vmux_ecs::Operation".to_string(),
            consumer: "OperationLifecycle".to_string(),
            byte_size: std::mem::size_of::<Operation>() as u64,
        };
        record_entry(&mut session, &mut ring, &redaction, now, &req);
    }
}

fn handle_queries(
    mut requests: MessageReader<InspectTraceQueryRequest>,
    session: Res<TraceSession>,
    ring: Res<TraceRing>,
    mut responses: MessageWriter<InspectTraceQueryResponse>,
) {
    for req in requests.read() {
        responses.write(InspectTraceQueryResponse {
            correlation_id: req.correlation_id,
            page: query_trace_ring(&ring, &session, &req.query),
        });
    }
}

fn project_traces(
    session: Res<TraceSession>,
    ring: Res<TraceRing>,
    mut subs: Query<(&InspectSubscription, &mut InspectProjection)>,
) {
    for (sub, mut projection) in &mut subs {
        if !sub.dirty && !session.recording {
            continue;
        }
        let page = query_trace_ring(&ring, &session, &sub.trace_query);
        if projection.trace != page {
            projection.trace = page;
            projection.revision = projection.revision.wrapping_add(1);
        }
    }
}

fn record_entry(
    session: &mut TraceSession,
    ring: &mut TraceRing,
    redaction: &RedactionRegistry,
    timestamp_ms: i64,
    req: &TraceRecordRequest,
) {
    let type_redacted = crate::redaction::is_type_redacted(redaction, None, &req.type_name);
    let field_redacted = crate::redaction::is_field_redacted(redaction, &req.summary);
    let redacted = type_redacted || field_redacted;
    let summary = if redacted {
        "[REDACTED]".to_string()
    } else if req.summary.len() > MAX_SUMMARY_BYTES {
        let mut end = MAX_SUMMARY_BYTES;
        while !req.summary.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        format!("{}...", &req.summary[..end])
    } else {
        req.summary.clone()
    };
    session.next_sequence = session.next_sequence.saturating_add(1);
    push_ring(
        ring,
        TraceEntry {
            sequence: session.next_sequence,
            timestamp_ms,
            boundary: req.boundary,
            type_name: req.type_name.clone(),
            short_name: short_type_name(&req.type_name),
            summary,
            entity: req.entity,
            correlation_id: req.correlation_id,
            producer: req.producer.clone(),
            consumer: req.consumer.clone(),
            byte_size: req.byte_size,
            redacted,
        },
    );
}
