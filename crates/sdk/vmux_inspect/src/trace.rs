use std::any;
use std::collections::VecDeque;
use std::mem;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{TraceBoundary, TraceEntry, TracePage, TraceQuery};
use vmux_ecs::{Operation, UnixMillis};

use crate::detail::TypeName;
use crate::redaction::{RedactedField, RedactedType, RedactionConfig};
use crate::{InspectProbeSet, InspectProbeUpdateSet, Projection, Subscription};

pub const MAX_TRACE_ENTRIES: usize = 2_048;
pub const MAX_TRACE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SUMMARY_BYTES: usize = 512;

pub struct TraceTapPlugin;

impl Plugin for TraceTapPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TraceRecordRequest>()
            .add_message::<TraceAuditRequest>()
            .add_message::<TraceControlRequest>()
            .add_message::<TraceControlResponse>()
            .add_message::<TraceQueryRequest>()
            .add_message::<TraceQueryResponse>()
            .add_systems(
                Update,
                (
                    apply_control,
                    ingest_records,
                    tap_operations,
                    answer_queries,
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
pub struct TraceControlRequest {
    pub correlation_id: u64,
    pub recording: Option<bool>,
    pub clear: bool,
}

#[derive(Message, Clone, Debug)]
pub struct TraceControlResponse {
    pub correlation_id: u64,
    pub recording: bool,
}

#[derive(Message, Clone, Debug)]
pub struct TraceQueryRequest {
    pub correlation_id: u64,
    pub query: TraceQuery,
}

#[derive(Message, Clone, Debug)]
pub struct TraceQueryResponse {
    pub correlation_id: u64,
    pub page: TracePage,
}

fn apply_control(
    mut requests: PopulatedMessageReader<TraceControlRequest>,
    mut session: Single<&mut TraceSession>,
    mut ring: Single<&mut TraceRing>,
    mut responses: MessageWriter<TraceControlResponse>,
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
        responses.write(TraceControlResponse {
            correlation_id: req.correlation_id,
            recording: session.recording,
        });
    }
}

fn ingest_records(
    mut requests: PopulatedMessageReader<TraceRecordRequest>,
    mut session: Single<&mut TraceSession>,
    mut ring: Single<&mut TraceRing>,
    redaction: Single<&RedactionConfig>,
) {
    if !session.recording {
        requests.clear();
        return;
    }
    let timestamp_ms = UnixMillis::now().0;
    for req in requests.read() {
        let redacted = bool::from(RedactedType {
            config: *redaction,
            type_id: None,
            type_name: &req.type_name,
        }) || bool::from(RedactedField {
            config: *redaction,
            field_name: &req.summary,
        });
        let summary = if redacted {
            "[REDACTED]".to_string()
        } else if req.summary.len() > MAX_SUMMARY_BYTES {
            let end = req.summary.floor_char_boundary(MAX_SUMMARY_BYTES);
            format!("{}...", req.summary.get(..end).unwrap_or_default())
        } else {
            req.summary.clone()
        };
        session.next_sequence = session.next_sequence.saturating_add(1);
        let entry = TraceEntry {
            sequence: session.next_sequence,
            timestamp_ms,
            boundary: req.boundary,
            type_name: req.type_name.clone(),
            short_name: String::from(TypeName(&req.type_name)),
            summary,
            entity: req.entity,
            correlation_id: req.correlation_id,
            producer: req.producer.clone(),
            consumer: req.consumer.clone(),
            byte_size: req.byte_size,
            redacted,
        };
        let entry_bytes = (entry.type_name.len()
            + entry.short_name.len()
            + entry.summary.len()
            + entry.producer.len()
            + entry.consumer.len()
            + 96) as u64;
        ring.ring_bytes = ring.ring_bytes.saturating_add(entry_bytes);
        ring.total_recorded = ring.total_recorded.saturating_add(1);
        ring.entries.push_back(entry);
        while ring.entries.len() > MAX_TRACE_ENTRIES || ring.ring_bytes > MAX_TRACE_BYTES {
            let Some(evicted) = ring.entries.pop_front() else {
                break;
            };
            let evicted_bytes = (evicted.type_name.len()
                + evicted.short_name.len()
                + evicted.summary.len()
                + evicted.producer.len()
                + evicted.consumer.len()
                + 96) as u64;
            ring.ring_bytes = ring.ring_bytes.saturating_sub(evicted_bytes);
            ring.dropped_count = ring.dropped_count.saturating_add(1);
        }
    }
}

fn ingest_audits(
    mut requests: PopulatedMessageReader<TraceAuditRequest>,
    mut session: Single<&mut TraceSession>,
    mut ring: Single<&mut TraceRing>,
    redaction: Single<&RedactionConfig>,
) {
    let timestamp_ms = UnixMillis::now().0;
    for audit in requests.read() {
        let req = &audit.0;
        let redacted = bool::from(RedactedType {
            config: *redaction,
            type_id: None,
            type_name: &req.type_name,
        }) || bool::from(RedactedField {
            config: *redaction,
            field_name: &req.summary,
        });
        let summary = if redacted {
            "[REDACTED]".to_string()
        } else if req.summary.len() > MAX_SUMMARY_BYTES {
            let end = req.summary.floor_char_boundary(MAX_SUMMARY_BYTES);
            format!("{}...", req.summary.get(..end).unwrap_or_default())
        } else {
            req.summary.clone()
        };
        session.next_sequence = session.next_sequence.saturating_add(1);
        let entry = TraceEntry {
            sequence: session.next_sequence,
            timestamp_ms,
            boundary: req.boundary,
            type_name: req.type_name.clone(),
            short_name: String::from(TypeName(&req.type_name)),
            summary,
            entity: req.entity,
            correlation_id: req.correlation_id,
            producer: req.producer.clone(),
            consumer: req.consumer.clone(),
            byte_size: req.byte_size,
            redacted,
        };
        let entry_bytes = (entry.type_name.len()
            + entry.short_name.len()
            + entry.summary.len()
            + entry.producer.len()
            + entry.consumer.len()
            + 96) as u64;
        ring.ring_bytes = ring.ring_bytes.saturating_add(entry_bytes);
        ring.total_recorded = ring.total_recorded.saturating_add(1);
        ring.entries.push_back(entry);
        while ring.entries.len() > MAX_TRACE_ENTRIES || ring.ring_bytes > MAX_TRACE_BYTES {
            let Some(evicted) = ring.entries.pop_front() else {
                break;
            };
            let evicted_bytes = (evicted.type_name.len()
                + evicted.short_name.len()
                + evicted.summary.len()
                + evicted.producer.len()
                + evicted.consumer.len()
                + 96) as u64;
            ring.ring_bytes = ring.ring_bytes.saturating_sub(evicted_bytes);
            ring.dropped_count = ring.dropped_count.saturating_add(1);
        }
    }
}

fn tap_operations(
    changed: Populated<(NameOrEntity, &Operation), Changed<Operation>>,
    mut session: Single<&mut TraceSession>,
    mut ring: Single<&mut TraceRing>,
    redaction: Single<&RedactionConfig>,
) {
    if !session.recording {
        return;
    }
    let timestamp_ms = UnixMillis::now().0;
    for (target, operation) in &changed {
        let type_name = any::type_name::<Operation>().to_string();
        let raw_summary = format!("{target}: {operation:?}");
        let redacted = bool::from(RedactedType {
            config: *redaction,
            type_id: None,
            type_name: &type_name,
        }) || bool::from(RedactedField {
            config: *redaction,
            field_name: &raw_summary,
        });
        let summary = if redacted {
            "[REDACTED]".to_string()
        } else if raw_summary.len() > MAX_SUMMARY_BYTES {
            let end = raw_summary.floor_char_boundary(MAX_SUMMARY_BYTES);
            format!("{}...", raw_summary.get(..end).unwrap_or_default())
        } else {
            raw_summary
        };
        session.next_sequence = session.next_sequence.saturating_add(1);
        let entry = TraceEntry {
            sequence: session.next_sequence,
            timestamp_ms,
            boundary: TraceBoundary::ProcessJob,
            short_name: String::from(TypeName(&type_name)),
            type_name,
            summary,
            entity: Some(target.entity.to_bits()),
            correlation_id: None,
            producer: "vmux_ecs::Operation".to_string(),
            consumer: "OperationLifecycle".to_string(),
            byte_size: mem::size_of::<Operation>() as u64,
            redacted,
        };
        let entry_bytes = (entry.type_name.len()
            + entry.short_name.len()
            + entry.summary.len()
            + entry.producer.len()
            + entry.consumer.len()
            + 96) as u64;
        ring.ring_bytes = ring.ring_bytes.saturating_add(entry_bytes);
        ring.total_recorded = ring.total_recorded.saturating_add(1);
        ring.entries.push_back(entry);
        while ring.entries.len() > MAX_TRACE_ENTRIES || ring.ring_bytes > MAX_TRACE_BYTES {
            let Some(evicted) = ring.entries.pop_front() else {
                break;
            };
            let evicted_bytes = (evicted.type_name.len()
                + evicted.short_name.len()
                + evicted.summary.len()
                + evicted.producer.len()
                + evicted.consumer.len()
                + 96) as u64;
            ring.ring_bytes = ring.ring_bytes.saturating_sub(evicted_bytes);
            ring.dropped_count = ring.dropped_count.saturating_add(1);
        }
    }
}

fn answer_queries(
    mut requests: PopulatedMessageReader<TraceQueryRequest>,
    ring: Single<&TraceRing>,
    session: Single<&TraceSession>,
    mut responses: MessageWriter<TraceQueryResponse>,
) {
    for req in requests.read() {
        let filter = &req.query;
        let needle = filter.search.trim().to_ascii_lowercase();
        let limit = usize::from(filter);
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
        responses.write(TraceQueryResponse {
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
    mut subs: Populated<(&Subscription, &mut Projection)>,
) {
    for (sub, mut projection) in &mut subs {
        if !sub.dirty && !session.recording {
            continue;
        }
        let filter = &sub.trace_query;
        let needle = filter.search.trim().to_ascii_lowercase();
        let limit = usize::from(filter);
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
