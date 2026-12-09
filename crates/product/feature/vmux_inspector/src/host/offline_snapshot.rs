use vmux_api::inspect::{
    ComponentValueRow, EntityDetail, PostMortemSnapshot, ResourceDetail, ResourceSummaryRow,
    SnapshotSummary, WorldPage, WorldSummary,
};
use vmux_inspect::TypeName;

use super::session::InspectorSession;

pub(super) struct OfflineSnapshotProjector<'a>(pub(super) &'a PostMortemSnapshot);

impl OfflineSnapshotProjector<'_> {
    pub(super) fn apply(&self, session: &mut InspectorSession) {
        let view = OfflineSnapshotView(self.0);
        session.graph = self.0.graph.clone();
        session.trace = self.0.trace.clone();
        session.world = view.world_page(session);
        session.entity_detail = view.entity_detail(session.selected_entity);
        session.resource_detail =
            OfflineResourceView(self.0).detail(session.selected_resource.as_deref());
        session.snapshots = vec![SnapshotSummary {
            id: self.0.snapshot.id.clone(),
            label: self.0.runtime.label.clone(),
            created_at_ms: 0,
            entity_count: self.0.snapshot.entities.len() as u64,
            resource_count: self.0.snapshot.resources.len() as u64,
            byte_size: self.0.snapshot.byte_size,
            pinned: true,
            trace_sequence: self.0.snapshot.trace_sequence,
        }];
        session.remote_refresh_needed = false;
        session.dirty = true;
    }
}

pub(super) struct OfflineSnapshotView<'a>(pub(super) &'a PostMortemSnapshot);

impl OfflineSnapshotView<'_> {
    pub(super) fn world_page(&self, session: &InspectorSession) -> WorldPage {
        let search = session.search.to_ascii_lowercase();
        let comp = session.component_filter.to_ascii_lowercase();
        let matching: Vec<_> = self
            .0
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
        let resources = self
            .0
            .snapshot
            .resources
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let meta = SnapshotValueMeta(&e.value_json);
                ResourceSummaryRow {
                    id: i as u64,
                    name: e.name.clone(),
                    short_name: TypeName(&e.name).short(),
                    reflected: meta.is_reflected(),
                    redacted: meta.is_redacted(),
                    size_bytes: e.value_json.len() as u64,
                }
            })
            .collect();
        WorldPage {
            summary: WorldSummary {
                entity_count: self.0.snapshot.entities.len() as u64,
                resource_count: self.0.snapshot.resources.len() as u64,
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

    pub(super) fn entity_detail(&self, selected: Option<u64>) -> Option<EntityDetail> {
        let entity = selected?;
        let entry = self
            .0
            .snapshot
            .entities
            .iter()
            .find(|e| e.entity == entity)?;
        let components = entry
            .components
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let meta = SnapshotValueMeta(&c.value_json);
                ComponentValueRow {
                    id: i as u64,
                    name: c.name.clone(),
                    short_name: TypeName(&c.name).short(),
                    storage: "Snapshot".to_string(),
                    size_bytes: c.value_json.len() as u64,
                    reflected: meta.is_reflected(),
                    redacted: meta.is_redacted(),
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

pub(super) struct OfflineResourceView<'a>(pub(super) &'a PostMortemSnapshot);

impl OfflineResourceView<'_> {
    pub(super) fn detail(&self, selected: Option<&str>) -> Option<ResourceDetail> {
        let name = selected?;
        self.0
            .snapshot
            .resources
            .iter()
            .enumerate()
            .find(|(_, r)| r.name == name || TypeName(&r.name).short() == name)
            .map(|(i, e)| {
                let meta = SnapshotValueMeta(&e.value_json);
                ResourceDetail {
                    id: i as u64,
                    name: e.name.clone(),
                    short_name: TypeName(&e.name).short(),
                    reflected: meta.is_reflected(),
                    redacted: meta.is_redacted(),
                    size_bytes: e.value_json.len() as u64,
                    value_json: e.value_json.clone(),
                    source_file: None,
                }
            })
    }
}

pub(super) struct SnapshotValueMeta<'a>(pub(super) &'a str);

impl SnapshotValueMeta<'_> {
    pub(super) fn is_redacted(&self) -> bool {
        self.0.contains("[REDACTED]") || self.0.starts_with("[REDACTED:")
    }

    pub(super) fn is_reflected(&self) -> bool {
        !self.0.is_empty() && !self.is_redacted() && !self.0.starts_with("<opaque ")
    }
}
