use std::collections::VecDeque;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::inspect::{TraceBoundary, TraceEntry, TracePage, TraceQuery};
use vmux_ecs::{Operation, UnixMillis};

use crate::detail::TypeName;
use crate::redaction::{RedactedField, RedactedType, RedactionConfig};
use crate::{InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription};

pub const MAX_TRACE_ENTRIES: usize = 2_048;
pub const MAX_TRACE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SUMMARY_BYTES: usize = 512;

pub struct TraceTapPlugin;

impl Plugin for TraceTapPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TraceRecordRequest>()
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
        let world = app.world_mut();
        let session = world
            .query_filtered::<Entity, With<TraceSession>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Inspect trace session"), TraceSession::default()))
                    .id()
            });
        if world.query::<&TraceRing>().iter(world).next().is_none() {
            world.entity_mut(session).insert(TraceRing::default());
        }
        if world
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Inspect redaction"), RedactionConfig::default()));
        }
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct TraceSession {
    pub recording: bool,
    pub next_sequence: u64,
}

#[derive(Component, Clone, Debug, Default)]
pub struct TraceRing {
    pub entries: VecDeque<TraceEntry>,
    pub ring_bytes: u64,
    pub total_recorded: u64,
    pub dropped_count: u64,
}

#[derive(SystemParam)]
struct TraceWriter<'w, 's> {
    session: Single<'w, 's, &'static mut TraceSession>,
    ring: Single<'w, 's, &'static mut TraceRing>,
    redaction: Single<'w, 's, &'static RedactionConfig>,
}

impl TraceWriter<'_, '_> {
    fn estimate_bytes(entry: &TraceEntry) -> u64 {
        (entry.type_name.len()
            + entry.short_name.len()
            + entry.summary.len()
            + entry.producer.len()
            + entry.consumer.len()
            + 96) as u64
    }

    fn push(&mut self, entry: TraceEntry) {
        let entry_bytes = Self::estimate_bytes(&entry);
        self.ring.ring_bytes = self.ring.ring_bytes.saturating_add(entry_bytes);
        self.ring.total_recorded = self.ring.total_recorded.saturating_add(1);
        self.ring.entries.push_back(entry);
        while self.ring.entries.len() > MAX_TRACE_ENTRIES || self.ring.ring_bytes > MAX_TRACE_BYTES
        {
            let Some(evicted) = self.ring.entries.pop_front() else {
                break;
            };
            self.ring.ring_bytes = self
                .ring
                .ring_bytes
                .saturating_sub(Self::estimate_bytes(&evicted));
            self.ring.dropped_count = self.ring.dropped_count.saturating_add(1);
        }
    }

    fn record(&mut self, timestamp_ms: i64, req: &TraceRecordRequest) {
        let type_redacted = bool::from(RedactedType {
            config: *self.redaction,
            type_id: None,
            type_name: &req.type_name,
        });
        let field_redacted = bool::from(RedactedField {
            config: *self.redaction,
            field_name: &req.summary,
        });
        let redacted = type_redacted || field_redacted;
        let summary = if redacted {
            "[REDACTED]".to_string()
        } else if req.summary.len() > MAX_SUMMARY_BYTES {
            let end = req.summary.floor_char_boundary(MAX_SUMMARY_BYTES);
            format!("{}...", req.summary.get(..end).unwrap_or_default())
        } else {
            req.summary.clone()
        };
        self.session.next_sequence = self.session.next_sequence.saturating_add(1);
        self.push(TraceEntry {
            sequence: self.session.next_sequence,
            timestamp_ms,
            boundary: req.boundary,
            type_name: req.type_name.clone(),
            short_name: TypeName(&req.type_name).short(),
            summary,
            entity: req.entity,
            correlation_id: req.correlation_id,
            producer: req.producer.clone(),
            consumer: req.consumer.clone(),
            byte_size: req.byte_size,
            redacted,
        });
    }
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
    mut requests: PopulatedMessageReader<InspectTraceControlRequest>,
    mut session: Single<&mut TraceSession>,
    mut ring: Single<&mut TraceRing>,
    mut responses: MessageWriter<InspectTraceControlResponse>,
) {
    for req in requests.read() {
        if let Some(recording) = req.recording {
            session.recording = recording;
        }
        if req.clear {
            ring.entries.clear();
            ring.ring_bytes = 0;
            ring.dropped_count = 0;
        }
        responses.write(InspectTraceControlResponse {
            correlation_id: req.correlation_id,
            recording: session.recording,
        });
    }
}

fn ingest_records(
    mut requests: PopulatedMessageReader<TraceRecordRequest>,
    mut writer: TraceWriter,
) {
    if !writer.session.recording {
        requests.clear();
        return;
    }
    let now = UnixMillis::now().0;
    for req in requests.read() {
        writer.record(now, req);
    }
}

fn ingest_audits(mut requests: PopulatedMessageReader<TraceAuditRequest>, mut writer: TraceWriter) {
    let now = UnixMillis::now().0;
    for req in requests.read() {
        writer.record(now, &req.0);
    }
}

fn tap_operations(
    changed: Populated<(NameOrEntity, &Operation), Changed<Operation>>,
    mut writer: TraceWriter,
) {
    if !writer.session.recording {
        return;
    }
    let now = UnixMillis::now().0;
    for (target, operation) in &changed {
        let req = TraceRecordRequest {
            boundary: TraceBoundary::ProcessJob,
            type_name: std::any::type_name::<Operation>().to_string(),
            summary: format!("{target}: {operation:?}"),
            entity: Some(target.entity.to_bits()),
            correlation_id: None,
            producer: "vmux_ecs::Operation".to_string(),
            consumer: "OperationLifecycle".to_string(),
            byte_size: std::mem::size_of::<Operation>() as u64,
        };
        writer.record(now, &req);
    }
}

fn handle_queries(
    mut requests: PopulatedMessageReader<InspectTraceQueryRequest>,
    ring: Single<&TraceRing>,
    session: Single<&TraceSession>,
    mut responses: MessageWriter<InspectTraceQueryResponse>,
) {
    for req in requests.read() {
        let filter = &req.query;
        let needle = filter.search.trim().to_ascii_lowercase();
        let limit = filter.effective_limit();
        let mut matched = Vec::new();
        for entry in ring.entries.iter().rev() {
            if filter.boundary.is_some_and(|b| entry.boundary != b)
                || filter.entity.is_some_and(|e| entry.entity != Some(e))
                || filter.from_seq.is_some_and(|s| entry.sequence < s)
                || filter.to_seq.is_some_and(|s| entry.sequence > s)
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
        responses.write(InspectTraceQueryResponse {
            correlation_id: req.correlation_id,
            page: TracePage {
                recording: session.recording,
                total_recorded: ring.total_recorded,
                dropped_count: ring.dropped_count,
                ring_bytes: ring.ring_bytes,
                entries: matched,
            },
        });
    }
}

fn project_traces(
    ring: Single<&TraceRing>,
    session: Single<&TraceSession>,
    mut subs: Populated<(&InspectSubscription, &mut InspectProjection)>,
) {
    for (sub, mut projection) in &mut subs {
        if !sub.dirty && !session.recording {
            continue;
        }
        let filter = &sub.trace_query;
        let needle = filter.search.trim().to_ascii_lowercase();
        let limit = filter.effective_limit();
        let mut matched = Vec::new();
        for entry in ring.entries.iter().rev() {
            if filter.boundary.is_some_and(|b| entry.boundary != b)
                || filter.entity.is_some_and(|e| entry.entity != Some(e))
                || filter.from_seq.is_some_and(|s| entry.sequence < s)
                || filter.to_seq.is_some_and(|s| entry.sequence > s)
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
        let page = TracePage {
            recording: session.recording,
            total_recorded: ring.total_recorded,
            dropped_count: ring.dropped_count,
            ring_bytes: ring.ring_bytes,
            entries: matched,
        };
        if projection.trace != page {
            projection.trace = page;
            projection.revision = projection.revision.wrapping_add(1);
        }
    }
}
