use std::collections::HashMap;

use vmux_api::inspect::{
    ComponentDiffRow, EntityDiffRow, EntitySummaryRow, ResourceDiffRow, SnapshotData, SnapshotDiff,
    SnapshotEntityEntry,
};

const MAX_DIFF_ROWS: usize = 200;

pub fn compute(before: &SnapshotData, after: &SnapshotData) -> SnapshotDiff {
    let mut added_entities = Vec::new();
    let mut removed_entities = Vec::new();
    let mut modified_entities = Vec::new();
    let mut modified_resources = Vec::new();
    let mut truncated = false;

    diff_entities(
        before,
        after,
        &mut added_entities,
        &mut removed_entities,
        &mut modified_entities,
        &mut truncated,
    );
    diff_resources(before, after, &mut modified_resources, &mut truncated);

    SnapshotDiff {
        before_id: before.id.clone(),
        after_id: after.id.clone(),
        before_trace_seq: before.trace_sequence,
        after_trace_seq: after.trace_sequence,
        added_entities,
        removed_entities,
        modified_entities,
        modified_resources,
        truncated,
    }
}

fn diff_entities(
    before: &SnapshotData,
    after: &SnapshotData,
    added: &mut Vec<EntitySummaryRow>,
    removed: &mut Vec<EntitySummaryRow>,
    modified: &mut Vec<EntityDiffRow>,
    truncated: &mut bool,
) {
    let before_map: HashMap<&str, &SnapshotEntityEntry> = before
        .entities
        .iter()
        .map(|entry| (entry.key.as_str(), entry))
        .collect();
    let after_map: HashMap<&str, &SnapshotEntityEntry> = after
        .entities
        .iter()
        .map(|entry| (entry.key.as_str(), entry))
        .collect();

    for after_entity in &after.entities {
        if !before_map.contains_key(after_entity.key.as_str()) {
            if added.len() < MAX_DIFF_ROWS {
                added.push(after_entity.summary.clone());
            } else {
                *truncated = true;
            }
        }
    }

    for before_entity in &before.entities {
        let Some(after_entity) = after_map.get(before_entity.key.as_str()) else {
            if removed.len() < MAX_DIFF_ROWS {
                removed.push(before_entity.summary.clone());
            } else {
                *truncated = true;
            }
            continue;
        };
        let components = diff_components(before_entity, after_entity);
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

fn diff_components(
    before: &SnapshotEntityEntry,
    after: &SnapshotEntityEntry,
) -> Vec<ComponentDiffRow> {
    let before_map: HashMap<&str, &str> = before
        .components
        .iter()
        .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
        .collect();
    let after_map: HashMap<&str, &str> = after
        .components
        .iter()
        .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
        .collect();

    let mut diffs = Vec::new();
    for entry in &before.components {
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
    for entry in &after.components {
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

fn diff_resources(
    before: &SnapshotData,
    after: &SnapshotData,
    modified: &mut Vec<ResourceDiffRow>,
    truncated: &mut bool,
) {
    let before_map: HashMap<&str, &str> = before
        .resources
        .iter()
        .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
        .collect();
    let after_map: HashMap<&str, &str> = after
        .resources
        .iter()
        .map(|entry| (entry.name.as_str(), entry.value_json.as_str()))
        .collect();

    for entry in &before.resources {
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
    for entry in &after.resources {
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
