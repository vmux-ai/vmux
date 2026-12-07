use std::collections::HashMap;

use vmux_api::inspect::{
    ComponentDiffRow, EntityDiffRow, EntitySummaryRow, ResourceDiffRow, SnapshotData, SnapshotDiff,
    SnapshotEntityEntry,
};

const MAX_DIFF_ROWS: usize = 200;

#[derive(Clone, Copy)]
pub struct SnapshotDiffer<'a> {
    pub before: &'a SnapshotData,
    pub after: &'a SnapshotData,
}

impl<'a> SnapshotDiffer<'a> {
    pub fn compute(self) -> SnapshotDiff {
        let mut added_entities = Vec::new();
        let mut removed_entities = Vec::new();
        let mut modified_entities = Vec::new();
        let mut modified_resources = Vec::new();
        let mut truncated = false;

        self.diff_entities(
            &mut added_entities,
            &mut removed_entities,
            &mut modified_entities,
            &mut truncated,
        );
        ResourceDiffer {
            before: self.before,
            after: self.after,
        }
        .collect(&mut modified_resources, &mut truncated);

        SnapshotDiff {
            before_id: self.before.id.clone(),
            after_id: self.after.id.clone(),
            before_trace_seq: self.before.trace_sequence,
            after_trace_seq: self.after.trace_sequence,
            added_entities,
            removed_entities,
            modified_entities,
            modified_resources,
            truncated,
        }
    }

    fn diff_entities(
        self,
        added: &mut Vec<EntitySummaryRow>,
        removed: &mut Vec<EntitySummaryRow>,
        modified: &mut Vec<EntityDiffRow>,
        truncated: &mut bool,
    ) {
        let before_map: HashMap<&str, &SnapshotEntityEntry> = self
            .before
            .entities
            .iter()
            .map(|entry| (entry.key.as_str(), entry))
            .collect();
        let after_map: HashMap<&str, &SnapshotEntityEntry> = self
            .after
            .entities
            .iter()
            .map(|entry| (entry.key.as_str(), entry))
            .collect();

        for after_entity in &self.after.entities {
            if !before_map.contains_key(after_entity.key.as_str()) {
                if added.len() < MAX_DIFF_ROWS {
                    added.push(after_entity.summary.clone());
                } else {
                    *truncated = true;
                }
            }
        }

        for before_entity in &self.before.entities {
            let Some(after_entity) = after_map.get(before_entity.key.as_str()) else {
                if removed.len() < MAX_DIFF_ROWS {
                    removed.push(before_entity.summary.clone());
                } else {
                    *truncated = true;
                }
                continue;
            };
            let components = ComponentDiffer(before_entity, after_entity).collect();
            if !components.is_empty() {
                if modified.len() < MAX_DIFF_ROWS {
                    modified.push(EntityDiffRow {
                        key: before_entity.key.clone(),
                        entity: after_entity.entity,
                        name: after_entity.name.clone(),
                        components,
                    });
                } else {
                    *truncated = true;
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ComponentDiffer<'a>(&'a SnapshotEntityEntry, &'a SnapshotEntityEntry);

impl ComponentDiffer<'_> {
    fn collect(self) -> Vec<ComponentDiffRow> {
        let before_map: HashMap<&str, &str> = self
            .0
            .components
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();
        let after_map: HashMap<&str, &str> = self
            .1
            .components
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();

        let mut diffs = Vec::new();
        for entry in &self.0.components {
            match after_map.get(entry.name.as_str()) {
                Some(after_val) if *after_val == entry.value_json.as_str() => {}
                Some(after_val) => diffs.push(ComponentDiffRow {
                    name: entry.name.clone(),
                    before_json: Some(entry.value_json.clone()),
                    after_json: Some((*after_val).to_string()),
                }),
                None => diffs.push(ComponentDiffRow {
                    name: entry.name.clone(),
                    before_json: Some(entry.value_json.clone()),
                    after_json: None,
                }),
            }
        }
        for entry in &self.1.components {
            if !before_map.contains_key(entry.name.as_str()) {
                diffs.push(ComponentDiffRow {
                    name: entry.name.clone(),
                    before_json: None,
                    after_json: Some(entry.value_json.clone()),
                });
            }
        }
        diffs
    }
}

#[derive(Clone, Copy)]
struct ResourceDiffer<'a> {
    before: &'a SnapshotData,
    after: &'a SnapshotData,
}

impl ResourceDiffer<'_> {
    fn collect(self, modified: &mut Vec<ResourceDiffRow>, truncated: &mut bool) {
        let before_map: HashMap<&str, &str> = self
            .before
            .resources
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();
        let after_map: HashMap<&str, &str> = self
            .after
            .resources
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();

        for entry in &self.before.resources {
            let change = match after_map.get(entry.name.as_str()) {
                Some(after_val) if *after_val == entry.value_json.as_str() => None,
                Some(after_val) => Some((
                    Some(entry.value_json.clone()),
                    Some((*after_val).to_string()),
                )),
                None => Some((Some(entry.value_json.clone()), None)),
            };
            if let Some((before_json, after_json)) = change {
                if modified.len() < MAX_DIFF_ROWS {
                    modified.push(ResourceDiffRow {
                        name: entry.name.clone(),
                        before_json,
                        after_json,
                    });
                } else {
                    *truncated = true;
                }
            }
        }
        for entry in &self.after.resources {
            if !before_map.contains_key(entry.name.as_str()) {
                if modified.len() < MAX_DIFF_ROWS {
                    modified.push(ResourceDiffRow {
                        name: entry.name.clone(),
                        before_json: None,
                        after_json: Some(entry.value_json.clone()),
                    });
                } else {
                    *truncated = true;
                }
            }
        }
    }
}
