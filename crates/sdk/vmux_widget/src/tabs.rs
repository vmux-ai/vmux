use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::{Active, Order};

pub struct TabsPlugin;

impl Plugin for TabsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TabOpenRequest>()
            .add_message::<TabActivateRequest>()
            .add_message::<TabCloseRequest>()
            .add_message::<TabReorderRequest>()
            .configure_sets(
                Update,
                (
                    TabsSet::Open,
                    TabsSet::Activate,
                    TabsSet::Close,
                    TabsSet::Reorder,
                )
                    .chain(),
            )
            .add_systems(Update, open.in_set(TabsSet::Open))
            .add_systems(Update, activate.in_set(TabsSet::Activate))
            .add_systems(Update, close.in_set(TabsSet::Close))
            .add_systems(Update, reorder.in_set(TabsSet::Reorder));
    }
}

#[vmux_ecs::system_set]
pub enum TabsSet {
    Open,
    Activate,
    Close,
    Reorder,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TabEntry {
    pub id: String,
    pub label: String,
    pub closable: bool,
    pub badge: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabDirty;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabOpenRequest {
    pub id: String,
    pub label: String,
    pub closable: bool,
    pub badge: Option<String>,
    pub activate: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabActivateRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabCloseRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TabReorderRequest {
    pub id: String,
    pub target_index: usize,
}

fn open(
    mut requests: MessageReader<TabOpenRequest>,
    mut existing: Query<(Entity, &mut TabEntry, &Order, Has<Active>)>,
    mut commands: Commands,
) {
    let mut existing_by_id = std::collections::HashMap::<String, Entity>::new();
    let mut next_order = 0u32;
    let mut active_existing = Vec::new();
    for (entity, entry, order, is_active) in &existing {
        existing_by_id.insert(entry.id.clone(), entity);
        next_order = next_order.max(order.0.saturating_add(1));
        if is_active {
            active_existing.push(entity);
        }
    }
    let mut spawned_by_id = std::collections::HashMap::<String, (Entity, TabEntry, u32)>::new();
    let mut active_target: Option<Entity> = None;

    for request in requests.read() {
        if let Some(&entity) = existing_by_id.get(&request.id) {
            if let Ok((_, mut entry, _, _)) = existing.get_mut(entity) {
                entry.label = request.label.clone();
                entry.closable = request.closable;
                entry.badge = request.badge.clone();
            }
            if request.activate {
                active_target = Some(entity);
            }
            continue;
        }
        if let Some((entity, entry, _)) = spawned_by_id.get_mut(&request.id) {
            entry.label = request.label.clone();
            entry.closable = request.closable;
            entry.badge = request.badge.clone();
            if request.activate {
                active_target = Some(*entity);
            }
            continue;
        }
        let order = next_order;
        next_order = next_order.saturating_add(1);
        let entity = commands.spawn_empty().id();
        let entry = TabEntry {
            id: request.id.clone(),
            label: request.label.clone(),
            closable: request.closable,
            badge: request.badge.clone(),
        };
        spawned_by_id.insert(request.id.clone(), (entity, entry, order));
        if request.activate {
            active_target = Some(entity);
        }
    }

    for (_, (entity, entry, order)) in spawned_by_id {
        commands.entity(entity).insert((entry, Order(order)));
    }
    if let Some(target) = active_target {
        for entity in active_existing {
            if entity != target {
                commands.entity(entity).try_remove::<Active>();
            }
        }
        commands.entity(target).try_insert(Active);
    }
}

fn activate(
    mut requests: MessageReader<TabActivateRequest>,
    tabs: Query<(Entity, &TabEntry, Has<Active>)>,
    mut commands: Commands,
) {
    let mut final_target = None;
    for request in requests.read() {
        if let Some((entity, _, _)) = tabs.iter().find(|(_, entry, _)| entry.id == request.id) {
            final_target = Some(entity);
        }
    }
    let Some(target_entity) = final_target else {
        return;
    };
    for (entity, _, is_active) in &tabs {
        if entity == target_entity {
            if !is_active {
                commands.entity(entity).try_insert(Active);
            }
        } else if is_active {
            commands.entity(entity).try_remove::<Active>();
        }
    }
}

fn close(
    mut requests: MessageReader<TabCloseRequest>,
    tabs: Query<(Entity, &TabEntry, &Order, Has<Active>)>,
    mut commands: Commands,
) {
    let mut ordered: Vec<(Entity, String, bool, u32, bool)> = tabs
        .iter()
        .map(|(entity, entry, order, active)| {
            (entity, entry.id.clone(), entry.closable, order.0, active)
        })
        .collect();
    ordered.sort_by_key(|(_, _, _, order, _)| *order);
    let mut closed = Vec::new();
    let mut active_changed = false;

    for request in requests.read() {
        let Some(pos) = ordered
            .iter()
            .position(|(_, id, _, _, _)| id == &request.id)
        else {
            continue;
        };
        if !ordered[pos].2 {
            continue;
        }
        let (closing_entity, _, _, _, was_active) = ordered.remove(pos);
        closed.push(closing_entity);
        if was_active && !ordered.is_empty() {
            let fallback_idx = pos.min(ordered.len() - 1);
            ordered[fallback_idx].4 = true;
            active_changed = true;
        }
    }

    for entity in closed {
        commands.entity(entity).try_despawn();
    }
    if active_changed {
        for (entity, _, _, _, active) in ordered {
            if active {
                commands.entity(entity).try_insert(Active);
            }
        }
    }
}

fn reorder(
    mut requests: MessageReader<TabReorderRequest>,
    mut tabs: Query<(Entity, &TabEntry, &mut Order)>,
) {
    for request in requests.read() {
        let mut ordered: Vec<(Entity, String, u32)> = tabs
            .iter()
            .map(|(entity, entry, order)| (entity, entry.id.clone(), order.0))
            .collect();
        ordered.sort_by_key(|(_, _, order)| *order);
        let Some(from_idx) = ordered.iter().position(|(_, id, _)| id == &request.id) else {
            continue;
        };
        let moved = ordered.remove(from_idx);
        let to_idx = request.target_index.min(ordered.len());
        ordered.insert(to_idx, moved);
        for (index, (entity, _, _)) in ordered.into_iter().enumerate() {
            if let Ok((_, _, mut order)) = tabs.get_mut(entity) {
                order.0 = u32::try_from(index).unwrap_or(u32::MAX);
            }
        }
    }
}
