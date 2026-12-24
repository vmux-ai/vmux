use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{PlanEntryUpdate, PlanItemPriority, PlanItemStatus};
use vmux_ecs::{Order, UpdatedAt};

use super::{
    Plan, PlanItem, PlanItemId, PlanRevision, PlanRuntimeBinding, PlanSource, PlanSourceItemId,
    PlanUpdateReceived,
};
use crate::{Session, SessionId};

#[derive(SystemParam)]
pub(super) struct PlanStore<'w, 's> {
    pub(super) sessions: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionId,
            Option<&'static Children>,
            Option<&'static mut PlanRuntimeBinding>,
        ),
        With<Session>,
    >,
    pub(super) plans: Query<
        'w,
        's,
        (
            Entity,
            &'static mut PlanRevision,
            &'static mut UpdatedAt,
            &'static mut PlanSource,
            Option<&'static Children>,
        ),
        With<Plan>,
    >,
    pub(super) items: Query<
        'w,
        's,
        (
            Entity,
            &'static Name,
            &'static Order,
            &'static PlanItemStatus,
            Option<&'static PlanItemPriority>,
            Option<&'static PlanSourceItemId>,
        ),
        With<PlanItem>,
    >,
}

impl PlanStore<'_, '_> {
    pub(super) fn spawn_items(
        commands: &mut Commands,
        plan_entity: Entity,
        session_id: &str,
        revision: u64,
        items: &[PlanEntryUpdate],
    ) {
        for (index, item) in items.iter().enumerate() {
            let order = index as u32;
            let item_id = match &item.source_item_id {
                Some(source_id) => format!("plan:{session_id}:item:{source_id}"),
                None => format!("plan:{session_id}:rev:{revision}:item:{order}"),
            };
            let mut spawned = commands.spawn((
                PlanItem,
                PlanItemId(item_id),
                Name::new(item.content.clone()),
                Order(order),
                item.status,
                ChildOf(plan_entity),
            ));
            if let Some(priority) = item.priority {
                spawned.insert(priority);
            }
            if let Some(source_item_id) = &item.source_item_id {
                spawned.insert(PlanSourceItemId(source_item_id.clone()));
            }
        }
    }

    pub(super) fn read_existing(
        items: &Query<
            '_,
            '_,
            (
                Entity,
                &'static Name,
                &'static Order,
                &'static PlanItemStatus,
                Option<&'static PlanItemPriority>,
                Option<&'static PlanSourceItemId>,
            ),
            With<PlanItem>,
        >,
        plan_children: Option<&Children>,
    ) -> (Vec<Entity>, Vec<PlanEntryUpdate>) {
        let mut old = Vec::new();
        let mut ordered = Vec::new();
        for child in plan_children.into_iter().flat_map(|c| c.iter()) {
            let Ok((e, n, o, s, p, src)) = items.get(child) else {
                continue;
            };
            old.push(e);
            ordered.push((
                o.0,
                PlanEntryUpdate {
                    content: n.as_str().to_string(),
                    status: *s,
                    priority: p.copied(),
                    source_item_id: src.map(|v| v.0.clone()),
                },
            ));
        }
        ordered.sort_by_key(|(order, _)| *order);
        (old, ordered.into_iter().map(|(_, entry)| entry).collect())
    }

    pub(super) fn coalesce<'a>(
        &self,
        updates: impl IntoIterator<Item = &'a PlanUpdateReceived>,
    ) -> Vec<(&'a PlanUpdateReceived, u64)> {
        let mut slots: HashMap<&str, usize> = HashMap::new();
        let mut winners: Vec<(&PlanUpdateReceived, u64)> = Vec::new();
        for update in updates {
            let current_gen = if let Some(&idx) = slots.get(update.session.0.as_str()) {
                winners[idx].1
            } else {
                let Some((_, _, _, binding)) = self
                    .sessions
                    .iter()
                    .find(|(_, id, _, _)| id.0 == update.session.0)
                else {
                    continue;
                };
                binding.map_or(0, |b| b.generation)
            };
            if update.generation > 0 && update.generation < current_gen {
                continue;
            }
            let next_gen = current_gen.max(update.generation);
            if let Some(&idx) = slots.get(update.session.0.as_str()) {
                winners[idx] = (update, next_gen);
            } else {
                slots.insert(update.session.0.as_str(), winners.len());
                winners.push((update, next_gen));
            }
        }
        winners
    }
}
