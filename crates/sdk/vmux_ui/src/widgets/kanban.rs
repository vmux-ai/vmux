use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub struct KanbanPlugin;

impl Plugin for KanbanPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<KanbanAddCardRequest>()
            .add_message::<KanbanMoveCardRequest>()
            .add_message::<KanbanRemoveCardRequest>()
            .configure_sets(Update, KanbanSet::Apply)
            .add_systems(
                Update,
                (add_card, move_card, remove_card)
                    .chain()
                    .in_set(KanbanSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum KanbanSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct KanbanColumnEntry {
    pub id: String,
    pub title: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct KanbanCardEntry {
    pub id: String,
    pub column_id: String,
    pub title: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct KanbanCardOrder(pub u32);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct KanbanAddCardRequest {
    pub id: String,
    pub column_id: String,
    pub title: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct KanbanMoveCardRequest {
    pub card_id: String,
    pub target_column_id: String,
    pub target_index: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct KanbanRemoveCardRequest {
    pub card_id: String,
}

fn add_card(
    mut requests: MessageReader<KanbanAddCardRequest>,
    cards: Query<(&KanbanCardEntry, &KanbanCardOrder)>,
    mut commands: Commands,
) {
    let mut existing_ids: Vec<String> = cards.iter().map(|(entry, _)| entry.id.clone()).collect();
    let mut next_orders: Vec<(String, u32)> = Vec::new();
    for (entry, order) in &cards {
        if let Some((_, next)) = next_orders
            .iter_mut()
            .find(|(col, _)| *col == entry.column_id)
        {
            *next = (*next).max(order.0.saturating_add(1));
        } else {
            next_orders.push((entry.column_id.clone(), order.0.saturating_add(1)));
        }
    }
    for request in requests.read() {
        if existing_ids.iter().any(|id| id == &request.id) {
            continue;
        }
        existing_ids.push(request.id.clone());
        let order = if let Some((_, next)) = next_orders
            .iter_mut()
            .find(|(col, _)| *col == request.column_id)
        {
            let assigned = *next;
            *next = next.saturating_add(1);
            assigned
        } else {
            next_orders.push((request.column_id.clone(), 1));
            0
        };
        commands.spawn((
            KanbanCardEntry {
                id: request.id.clone(),
                column_id: request.column_id.clone(),
                title: request.title.clone(),
            },
            KanbanCardOrder(order),
        ));
    }
}

fn move_card(
    mut requests: MessageReader<KanbanMoveCardRequest>,
    mut cards: Query<(Entity, &mut KanbanCardEntry, &mut KanbanCardOrder)>,
) {
    for request in requests.read() {
        let moved_info = cards
            .iter()
            .find(|(_, entry, _)| entry.id == request.card_id)
            .map(|(entity, entry, _)| (entity, entry.column_id.clone()));
        let Some((moved_entity, source_column_id)) = moved_info else {
            continue;
        };

        let mut target_list: Vec<(Entity, u32)> = cards
            .iter()
            .filter(|(entity, entry, _)| {
                *entity != moved_entity && entry.column_id == request.target_column_id
            })
            .map(|(entity, _, order)| (entity, order.0))
            .collect();
        target_list.sort_by_key(|(_, order)| *order);
        let insert_at = request.target_index.min(target_list.len());
        target_list.insert(insert_at, (moved_entity, 0));

        if let Ok((_, mut card, _)) = cards.get_mut(moved_entity) {
            card.column_id = request.target_column_id.clone();
        }
        for (index, (entity, _)) in target_list.into_iter().enumerate() {
            if let Ok((_, _, mut order)) = cards.get_mut(entity) {
                order.0 = u32::try_from(index).unwrap_or(u32::MAX);
            }
        }

        if source_column_id != request.target_column_id {
            let mut source_list: Vec<(Entity, u32)> = cards
                .iter()
                .filter(|(_, entry, _)| entry.column_id == source_column_id)
                .map(|(entity, _, order)| (entity, order.0))
                .collect();
            source_list.sort_by_key(|(_, order)| *order);
            for (index, (entity, _)) in source_list.into_iter().enumerate() {
                if let Ok((_, _, mut order)) = cards.get_mut(entity) {
                    order.0 = u32::try_from(index).unwrap_or(u32::MAX);
                }
            }
        }
    }
}

fn remove_card(
    mut requests: MessageReader<KanbanRemoveCardRequest>,
    mut cards: Query<(Entity, &KanbanCardEntry, &mut KanbanCardOrder)>,
    mut commands: Commands,
) {
    let mut removed_entities = Vec::new();
    let mut affected_columns = Vec::new();
    for request in requests.read() {
        let found = cards
            .iter()
            .find(|(entity, entry, _)| {
                !removed_entities.contains(entity) && entry.id == request.card_id
            })
            .map(|(entity, entry, _)| (entity, entry.column_id.clone()));
        let Some((entity, column_id)) = found else {
            continue;
        };
        removed_entities.push(entity);
        if !affected_columns.contains(&column_id) {
            affected_columns.push(column_id);
        }
        commands.entity(entity).despawn();
    }
    for column_id in affected_columns {
        let mut remaining: Vec<(Entity, u32)> = cards
            .iter()
            .filter(|(entity, entry, _)| {
                !removed_entities.contains(entity) && entry.column_id == column_id
            })
            .map(|(entity, _, order)| (entity, order.0))
            .collect();
        remaining.sort_by_key(|(_, order)| *order);
        for (index, (entity, _)) in remaining.into_iter().enumerate() {
            if let Ok((_, _, mut order)) = cards.get_mut(entity) {
                order.0 = u32::try_from(index).unwrap_or(u32::MAX);
            }
        }
    }
}
