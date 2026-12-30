use std::collections::HashMap;

use vmux_api::inspect::{
    ComponentDiffRow, EntityDiffRow, ResourceDiffRow, SnapshotData, SnapshotDiff,
    SnapshotEntityEntry,
};

const MAX_DIFF_ROWS: usize = 200;

#[derive(Clone, Copy)]
pub struct SnapshotDiffer<'a> {
    pub before: &'a SnapshotData,
    pub after: &'a SnapshotData,
}

impl From<SnapshotDiffer<'_>> for SnapshotDiff {
    fn from(differ: SnapshotDiffer<'_>) -> Self {
        let mut added_entities = Vec::new();
        let mut removed_entities = Vec::new();
        let mut modified_entities = Vec::new();
        let mut truncated = false;

        let before_map: HashMap<&str, &SnapshotEntityEntry> = differ
            .before
            .entities
            .iter()
            .map(|entry| (entry.key.as_str(), entry))
            .collect();
        let after_map: HashMap<&str, &SnapshotEntityEntry> = differ
            .after
            .entities
            .iter()
            .map(|entry| (entry.key.as_str(), entry))
            .collect();

        for after_entity in &differ.after.entities {
            if !before_map.contains_key(after_entity.key.as_str()) {
                if added_entities.len() < MAX_DIFF_ROWS {
                    added_entities.push(after_entity.summary.clone());
                } else {
                    truncated = true;
                }
            }
        }

        for before_entity in &differ.before.entities {
            let Some(after_entity) = after_map.get(before_entity.key.as_str()) else {
                if removed_entities.len() < MAX_DIFF_ROWS {
                    removed_entities.push(before_entity.summary.clone());
                } else {
                    truncated = true;
                }
                continue;
            };
            let components =
                Vec::<ComponentDiffRow>::from(ComponentDiffer(before_entity, after_entity));
            if !components.is_empty() {
                if modified_entities.len() < MAX_DIFF_ROWS {
                    modified_entities.push(EntityDiffRow {
                        key: before_entity.key.clone(),
                        entity: after_entity.entity,
                        name: after_entity.name.clone(),
                        components,
                    });
                } else {
                    truncated = true;
                }
            }
        }

        let (modified_resources, resources_truncated) =
            <(Vec<ResourceDiffRow>, bool)>::from(ResourceDiffer {
                before: differ.before,
                after: differ.after,
            });
        truncated |= resources_truncated;

        Self {
            before_id: differ.before.id.clone(),
            after_id: differ.after.id.clone(),
            before_trace_seq: differ.before.trace_sequence,
            after_trace_seq: differ.after.trace_sequence,
            added_entities,
            removed_entities,
            modified_entities,
            modified_resources,
            truncated,
        }
    }
}

#[derive(Clone, Copy)]
struct ComponentDiffer<'a>(&'a SnapshotEntityEntry, &'a SnapshotEntityEntry);

impl From<ComponentDiffer<'_>> for Vec<ComponentDiffRow> {
    fn from(differ: ComponentDiffer<'_>) -> Self {
        let before_map: HashMap<&str, &str> = differ
            .0
            .components
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();
        let after_map: HashMap<&str, &str> = differ
            .1
            .components
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();

        let mut diffs = Self::new();
        for entry in &differ.0.components {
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
        for entry in &differ.1.components {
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

impl From<ResourceDiffer<'_>> for (Vec<ResourceDiffRow>, bool) {
    fn from(differ: ResourceDiffer<'_>) -> Self {
        let mut modified = Vec::new();
        let mut truncated = false;
        let before_map: HashMap<&str, &str> = differ
            .before
            .resources
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();
        let after_map: HashMap<&str, &str> = differ
            .after
            .resources
            .iter()
            .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
            .collect();

        for entry in &differ.before.resources {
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
                    truncated = true;
                }
            }
        }
        for entry in &differ.after.resources {
            if !before_map.contains_key(entry.name.as_str()) {
                if modified.len() < MAX_DIFF_ROWS {
                    modified.push(ResourceDiffRow {
                        name: entry.name.clone(),
                        before_json: None,
                        after_json: Some(entry.value_json.clone()),
                    });
                } else {
                    truncated = true;
                }
            }
        }
        (modified, truncated)
    }
}
