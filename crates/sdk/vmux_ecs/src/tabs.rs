use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use crate::{Active, Order};

#[crate::plugin(configure)]
pub struct TabsPlugin;

impl TabsPlugin {
    fn configure(&self, app: &mut App) {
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

#[crate::system_set]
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
    for request in requests.read() {
        let mut matched = None;
        let mut max_order = 0u32;
        for (entity, mut entry, order, _) in &mut existing {
            max_order = max_order.max(order.0.saturating_add(1));
            if entry.id == request.id {
                entry.label = request.label.clone();
                entry.closable = request.closable;
                entry.badge = request.badge.clone();
                matched = Some(entity);
            }
        }
        if request.activate {
            for (entity, _, _, is_active) in &existing {
                if is_active && matched != Some(entity) {
                    commands.entity(entity).remove::<Active>();
                }
            }
        }
        if let Some(entity) = matched {
            if request.activate {
                commands.entity(entity).insert(Active);
            }
            continue;
        }
        let spawned = commands
            .spawn((
                TabEntry {
                    id: request.id.clone(),
                    label: request.label.clone(),
                    closable: request.closable,
                    badge: request.badge.clone(),
                },
                Order(max_order),
            ))
            .id();
        if request.activate {
            commands.entity(spawned).insert(Active);
        }
    }
}

fn activate(
    mut requests: MessageReader<TabActivateRequest>,
    tabs: Query<(Entity, &TabEntry, Has<Active>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let target = tabs
            .iter()
            .find(|(_, entry, _)| entry.id == request.id)
            .map(|(entity, _, _)| entity);
        let Some(target_entity) = target else {
            continue;
        };
        for (entity, _, is_active) in &tabs {
            if entity == target_entity {
                if !is_active {
                    commands.entity(entity).insert(Active);
                }
            } else if is_active {
                commands.entity(entity).remove::<Active>();
            }
        }
    }
}

fn close(
    mut requests: MessageReader<TabCloseRequest>,
    tabs: Query<(Entity, &TabEntry, &Order, Has<Active>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let mut ordered: Vec<(Entity, &TabEntry, u32, bool)> = tabs
            .iter()
            .map(|(entity, entry, order, active)| (entity, entry, order.0, active))
            .collect();
        ordered.sort_by_key(|(_, _, order, _)| *order);
        let Some(pos) = ordered
            .iter()
            .position(|(_, entry, _, _)| entry.id == request.id)
        else {
            continue;
        };
        let (closing_entity, entry, _, was_active) = ordered[pos];
        if !entry.closable {
            continue;
        }
        commands.entity(closing_entity).despawn();
        if was_active && ordered.len() > 1 {
            let fallback_idx = if pos + 1 < ordered.len() {
                pos + 1
            } else {
                pos - 1
            };
            commands.entity(ordered[fallback_idx].0).insert(Active);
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
