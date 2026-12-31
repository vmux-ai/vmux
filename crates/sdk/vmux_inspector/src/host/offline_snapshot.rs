use vmux_api::inspect::{
    ComponentValueRow, EntityDetail, PostMortemSnapshot, ResourceDetail, ResourceSummaryRow,
    SnapshotSummary, WorldPage, WorldSummary,
};
use vmux_inspect::TypeName;

use super::session::Session;

pub(super) struct OfflineSummaryView<'a>(pub(super) &'a PostMortemSnapshot);

impl From<OfflineSummaryView<'_>> for SnapshotSummary {
    fn from(OfflineSummaryView(snapshot): OfflineSummaryView<'_>) -> Self {
        Self {
            id: snapshot.snapshot.id.clone(),
            label: snapshot.runtime.label.clone(),
            created_at_ms: 0,
            entity_count: snapshot.snapshot.entities.len() as u64,
            resource_count: snapshot.snapshot.resources.len() as u64,
            byte_size: snapshot.snapshot.byte_size,
            pinned: true,
            trace_sequence: snapshot.snapshot.trace_sequence,
        }
    }
}

pub(super) struct WorldPageView<'a>(pub(super) &'a PostMortemSnapshot, pub(super) &'a Session);

impl From<WorldPageView<'_>> for WorldPage {
    fn from(WorldPageView(snapshot, session): WorldPageView<'_>) -> Self {
        let search = session.search.to_ascii_lowercase();
        let comp = session.component_filter.to_ascii_lowercase();
        let matching: Vec<_> = snapshot
            .snapshot
            .entities
            .iter()
            .filter(|e| {
                let has_c = |q: &str| {
                    e.summary
                        .components
                        .iter()
                        .any(|c| c.to_ascii_lowercase().contains(q))
                };
                (search.is_empty()
                    || e.name.to_ascii_lowercase().contains(&search)
                    || has_c(&search))
                    && (comp.is_empty() || has_c(&comp))
            })
            .map(|entry| entry.summary.clone())
            .collect();
        let total_matching = matching.len() as u64;
        let entities = matching
            .into_iter()
            .skip(session.offset as usize)
            .take(250)
            .collect();
        let resources = snapshot
            .snapshot
            .resources
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let redacted =
                    e.value_json.contains("[REDACTED]") || e.value_json.starts_with("[REDACTED:");
                let reflected =
                    !e.value_json.is_empty() && !redacted && !e.value_json.starts_with("<opaque ");
                ResourceSummaryRow {
                    id: i as u64,
                    name: e.name.clone(),
                    short_name: String::from(TypeName(&e.name)),
                    reflected,
                    redacted,
                    size_bytes: e.value_json.len() as u64,
                }
            })
            .collect();
        Self {
            summary: WorldSummary {
                entity_count: snapshot.snapshot.entities.len() as u64,
                resource_count: snapshot.snapshot.resources.len() as u64,
                ..Default::default()
            },
            entities,
            total_matching,
            offset: session.offset,
            limit: 250,
            resources,
            ..Default::default()
        }
    }
}

pub(super) struct EntityDetailView<'a>(pub(super) &'a PostMortemSnapshot, pub(super) Option<u64>);

impl From<EntityDetailView<'_>> for Option<EntityDetail> {
    fn from(EntityDetailView(snapshot, selected): EntityDetailView<'_>) -> Self {
        let entity = selected?;
        let entry = snapshot
            .snapshot
            .entities
            .iter()
            .find(|e| e.entity == entity)?;
        let components = entry
            .components
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let redacted =
                    c.value_json.contains("[REDACTED]") || c.value_json.starts_with("[REDACTED:");
                let reflected =
                    !c.value_json.is_empty() && !redacted && !c.value_json.starts_with("<opaque ");
                ComponentValueRow {
                    id: i as u64,
                    name: c.name.clone(),
                    short_name: String::from(TypeName(&c.name)),
                    storage: "Snapshot".to_string(),
                    size_bytes: c.value_json.len() as u64,
                    reflected,
                    redacted,
                    added_tick: 0,
                    changed_tick: 0,
                    value_json: c.value_json.clone(),
                }
            })
            .collect();
        Some(EntityDetail {
            entity: entry.entity,
            name: entry.name.clone(),
            components,
            relationships: Vec::new(),
            source_file: None,
        })
    }
}

pub(super) struct ResourceDetailView<'a>(
    pub(super) &'a PostMortemSnapshot,
    pub(super) Option<&'a str>,
);

impl From<ResourceDetailView<'_>> for Option<ResourceDetail> {
    fn from(ResourceDetailView(snapshot, selected): ResourceDetailView<'_>) -> Self {
        let name = selected?;
        snapshot
            .snapshot
            .resources
            .iter()
            .enumerate()
            .find(|(_, r)| r.name == name || String::from(TypeName(&r.name)) == name)
            .map(|(i, e)| {
                let redacted =
                    e.value_json.contains("[REDACTED]") || e.value_json.starts_with("[REDACTED:");
                let reflected =
                    !e.value_json.is_empty() && !redacted && !e.value_json.starts_with("<opaque ");
                ResourceDetail {
                    id: i as u64,
                    name: e.name.clone(),
                    short_name: String::from(TypeName(&e.name)),
                    reflected,
                    redacted,
                    size_bytes: e.value_json.len() as u64,
                    value_json: e.value_json.clone(),
                    source_file: None,
                }
            })
    }
}
