use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{PlanEntryUpdate, PlanItemPriority, PlanItemStatus};
use vmux_ecs::service::ServiceConnected;
use vmux_ecs::{CreatedAt, Order, UnixMillis, UpdatedAt};

use super::projection::{PlanChanges, PlanProjection};
use super::{
    Plan, PlanCommitted, PlanId, PlanItem, PlanItemId, PlanRevision, PlanRuntimeBinding,
    PlanSource, PlanSourceItemId, PlanSummary, PlanUpdateReceived,
};
use crate::{Document, DocumentKind, Session, SessionId};

type PlanItemQuery<'w, 's> = Query<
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
>;

#[derive(SystemParam)]
pub(super) struct PlanStore<'w, 's> {
    sessions: Query<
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
    plans: Query<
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
    items: PlanItemQuery<'w, 's>,
}

impl PlanStore<'_, '_> {
    fn spawn_items(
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

    fn read_existing(
        items: &PlanItemQuery<'_, '_>,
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

    fn coalesce<'a>(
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

pub(super) fn reset_runtime_bindings(
    connected: Query<(), Added<ServiceConnected>>,
    bindings: Query<Entity, (With<Session>, With<PlanRuntimeBinding>)>,
    mut commands: Commands,
) {
    if connected.is_empty() {
        return;
    }
    for entity in &bindings {
        commands.entity(entity).remove::<PlanRuntimeBinding>();
    }
}

pub(super) fn apply(
    mut updates: MessageReader<PlanUpdateReceived>,
    mut committed: MessageWriter<PlanCommitted>,
    mut store: PlanStore,
    mut commands: Commands,
) {
    let winners = store.coalesce(updates.read());
    for (update, generation) in winners {
        let Some((session_entity, session_id, children, binding)) = store
            .sessions
            .iter_mut()
            .find(|(_, id, _, _)| id.0 == update.session.0)
        else {
            continue;
        };
        let session_id = session_id.clone();
        if generation > 0 {
            match binding {
                Some(mut b) if generation > b.generation => b.generation = generation,
                Some(_) => {}
                None => {
                    commands
                        .entity(session_entity)
                        .insert(PlanRuntimeBinding { generation });
                }
            }
        }
        let existing_plan = children
            .into_iter()
            .flat_map(|c| c.iter())
            .find(|child| store.plans.contains(*child));
        let normalized = PlanProjection::normalize(&update.entries);
        if normalized.is_empty() {
            if let Some(plan_entity) = existing_plan {
                commands.entity(plan_entity).despawn();
                commands.entity(session_entity).remove::<PlanSummary>();
                committed.write(PlanCommitted {
                    session: session_id,
                    revision: 0,
                    cleared: true,
                });
            }
            continue;
        }
        let now = UnixMillis::now().0;
        let next_revision = if let Some(plan_entity) = existing_plan {
            let Ok((_, mut rev, mut updated, mut source, plan_children)) =
                store.plans.get_mut(plan_entity)
            else {
                continue;
            };
            let (old, existing) = PlanStore::read_existing(&store.items, plan_children);
            if existing == normalized {
                continue;
            }
            rev.0 += 1;
            updated.0 = now;
            if !update.source.provider.is_empty() {
                *source = update.source.clone();
            }
            for entity in old {
                commands.entity(entity).despawn();
            }
            PlanStore::spawn_items(
                &mut commands,
                plan_entity,
                &session_id.0,
                rev.0,
                &normalized,
            );
            rev.0
        } else {
            let plan_entity = commands
                .spawn((
                    Plan,
                    PlanId(format!("plan:{}", session_id.0)),
                    Document,
                    DocumentKind::Plan,
                    PlanRevision(1),
                    update.source.clone(),
                    CreatedAt(now),
                    UpdatedAt(now),
                    ChildOf(session_entity),
                ))
                .id();
            PlanStore::spawn_items(&mut commands, plan_entity, &session_id.0, 1, &normalized);
            1
        };
        commands
            .entity(session_entity)
            .insert(PlanChanges::summarize(next_revision, &normalized));
        committed.write(PlanCommitted {
            session: session_id,
            revision: next_revision,
            cleared: false,
        });
    }
}
