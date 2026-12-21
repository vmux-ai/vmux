use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

#[vmux_ecs::plugin(configure)]
pub struct KanbanPlugin;

impl KanbanPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<KanbanMoveCardRequest>()
            .configure_sets(Update, KanbanSet::Apply)
            .add_systems(Update, move_card.in_set(KanbanSet::Apply));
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
pub struct KanbanMoveCardRequest {
    pub card_id: String,
    pub target_column_id: String,
    pub target_index: usize,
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
