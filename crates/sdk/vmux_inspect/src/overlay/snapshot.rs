use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::observer::Observer;
use bevy_ecs::prelude::*;

use crate::detail::TypeName;

use super::InspectOverlaySet;
use super::model::{
    ExportInspectJsonRequest, InspectEntitySummary, InspectOverlayState, InspectResourceSummary,
    InspectSnapshot, InspectSnapshotUpdated, OverlayCursor, RefreshInspectSnapshotRequest,
};

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (capture, ApplyDeferred, notify, ApplyDeferred)
                .chain()
                .in_set(InspectOverlaySet::Snapshot),
        )
        .add_systems(Update, export_json.in_set(InspectOverlaySet::Export));
    }
}

fn capture(
    world: &World,
    mut requests: MessageReader<RefreshInspectSnapshotRequest>,
    overlays: Query<&InspectOverlayState>,
    snapshots: Query<(Entity, &InspectSnapshot)>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    let (Ok(overlay), Ok((snapshot_entity, current))) = (overlays.single(), snapshots.single())
    else {
        return;
    };
    let filter = overlay.filter_query.trim().to_ascii_lowercase();
    let resource_entities: HashSet<Entity> = world
        .resource_entities()
        .iter()
        .map(|(_, entity)| entity)
        .collect();
    let observer_id = world.components().component_id::<Observer>();

    let mut entities = Vec::new();
    for archetype in world.archetypes().iter() {
        if archetype.is_empty() {
            continue;
        }
        if observer_id.is_some_and(|id| archetype.contains(id)) {
            continue;
        }
        let mut components = Vec::new();
        for &comp_id in archetype.components() {
            if let Some(info) = world.components().get_info(comp_id) {
                components.push(TypeName(&info.name()).short());
            }
        }
        components.sort();
        components.dedup();
        let component_match = !filter.is_empty()
            && components
                .iter()
                .any(|name| name.to_ascii_lowercase().contains(&filter));

        for entry in archetype.entities() {
            let entity = entry.id();
            if resource_entities.contains(&entity) {
                continue;
            }
            let name = world.get::<Name>(entity).map(|n| n.as_str().to_string());
            let entity_bits = entity.to_bits();
            if !filter.is_empty() {
                let name_match = name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&filter));
                let id_match = entity_bits.to_string().contains(&filter)
                    || entity.index().to_string().contains(&filter);
                if !name_match && !component_match && !id_match {
                    continue;
                }
            }
            entities.push(InspectEntitySummary {
                entity_bits,
                name,
                component_count: components.len(),
                components: components.clone(),
            });
        }
    }
    entities.sort_by_key(|row| row.entity_bits);

    let mut resources = Vec::new();
    for (comp_id, _) in world.resource_entities().iter() {
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let type_name = TypeName(&info.name()).short();
        if !filter.is_empty() && !type_name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        resources.push(InspectResourceSummary { type_name });
    }
    resources.sort_by(|left, right| left.type_name.cmp(&right.type_name));
    resources.dedup();

    let revision = current.revision.saturating_add(1);
    let entity_count = entities.len();
    commands.entity(snapshot_entity).insert(InspectSnapshot {
        revision,
        entity_count,
        entities,
        resources,
        recent_events: current.recent_events.clone(),
        json_export: current.json_export.clone(),
    });
}

fn notify(
    snapshots: Query<&InspectSnapshot>,
    mut cursors: Query<&mut OverlayCursor>,
    mut writer: MessageWriter<InspectSnapshotUpdated>,
    mut commands: Commands,
) {
    let (Ok(snapshot), Ok(mut cursor)) = (snapshots.single(), cursors.single_mut()) else {
        return;
    };
    if snapshot.revision == cursor.last_notified_revision {
        return;
    }
    cursor.last_notified_revision = snapshot.revision;
    let updated = InspectSnapshotUpdated {
        revision: snapshot.revision,
        entity_count: snapshot.entity_count,
    };
    writer.write(updated);
    commands.trigger(updated);
}

fn export_json(
    mut requests: MessageReader<ExportInspectJsonRequest>,
    mut snapshots: Query<&mut InspectSnapshot>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok(mut snapshot) = snapshots.single_mut() else {
        return;
    };
    snapshot.json_export = None;
    if let Ok(json) = serde_json::to_string_pretty(&*snapshot) {
        snapshot.json_export = Some(json);
    }
}
