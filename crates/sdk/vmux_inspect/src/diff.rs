use vmux_api::inspect::{
    ComponentDiffRow, EntityDiffRow, EntitySummaryRow, ResourceDiffRow, SnapshotDiff,
};

use crate::snapshot::{SnapshotData, SnapshotEntityData};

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
    for (key, after_entity) in &after.entities {
        if !before.entities.contains_key(key) {
            if added.len() < MAX_DIFF_ROWS {
                added.push(after_entity.summary.clone());
            } else {
                *truncated = true;
            }
        }
    }

    for (key, before_entity) in &before.entities {
        let Some(after_entity) = after.entities.get(key) else {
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
                    key: key.clone(),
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
    before: &SnapshotEntityData,
    after: &SnapshotEntityData,
) -> Vec<ComponentDiffRow> {
    let mut diffs = Vec::new();
    for (name, before_val) in &before.components {
        match after.components.get(name) {
            Some(after_val) if after_val == before_val => {}
            Some(after_val) => diffs.push(ComponentDiffRow {
                name: name.clone(),
                before_json: Some(before_val.clone()),
                after_json: Some(after_val.clone()),
            }),
            None => diffs.push(ComponentDiffRow {
                name: name.clone(),
                before_json: Some(before_val.clone()),
                after_json: None,
            }),
        }
    }
    for (name, after_val) in &after.components {
        if !before.components.contains_key(name) {
            diffs.push(ComponentDiffRow {
                name: name.clone(),
                before_json: None,
                after_json: Some(after_val.clone()),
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
    for (name, before_val) in &before.resources {
        let change = match after.resources.get(name) {
            Some(after_val) if after_val == before_val => None,
            Some(after_val) => Some((Some(before_val.clone()), Some(after_val.clone()))),
            None => Some((Some(before_val.clone()), None)),
        };
        if let Some((before_json, after_json)) = change {
            if modified.len() < MAX_DIFF_ROWS {
                modified.push(ResourceDiffRow {
                    name: name.clone(),
                    before_json,
                    after_json,
                });
            } else {
                *truncated = true;
            }
        }
    }
    for (name, after_val) in &after.resources {
        if !before.resources.contains_key(name) {
            if modified.len() < MAX_DIFF_ROWS {
                modified.push(ResourceDiffRow {
                    name: name.clone(),
                    before_json: None,
                    after_json: Some(after_val.clone()),
                });
            } else {
                *truncated = true;
            }
        }
    }
}
