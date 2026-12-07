use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemSnapshot, PlanItemStatus, PlanSnapshot, PlanSummary,
    SessionId,
};
use vmux_ecs::{Order, UpdatedAt};

use super::{Plan, PlanId, PlanItem, PlanItemId, PlanRevision, PlanSource, PlanSourceItemId};
use crate::Session;

#[derive(SystemParam)]
pub struct PlanProjection<'w, 's> {
    sessions: Query<'w, 's, (Entity, &'static SessionId, Option<&'static Children>), With<Session>>,
    plans: Query<
        'w,
        's,
        (
            Entity,
            &'static PlanId,
            &'static PlanRevision,
            &'static UpdatedAt,
            Option<&'static PlanSource>,
            Option<&'static Children>,
        ),
        With<Plan>,
    >,
    items: Query<
        'w,
        's,
        (
            &'static PlanItemId,
            &'static Name,
            &'static Order,
            &'static PlanItemStatus,
            Option<&'static PlanItemPriority>,
            Option<&'static PlanSourceItemId>,
        ),
        With<PlanItem>,
    >,
}

impl PlanProjection<'_, '_> {
    pub fn snapshot(&self, session_id: &str) -> Option<PlanSnapshot> {
        let (_, _, children) = self.sessions.iter().find(|(_, id, _)| id.0 == session_id)?;
        for child in children?.iter() {
            let Ok((_, plan_id, revision, updated_at, source, plan_children)) =
                self.plans.get(child)
            else {
                continue;
            };
            let mut items = Vec::new();
            for item_entity in plan_children.into_iter().flat_map(|c| c.iter()) {
                let Ok((item_id, name, order, status, priority, source_item_id)) =
                    self.items.get(item_entity)
                else {
                    continue;
                };
                items.push(PlanItemSnapshot {
                    id: item_id.0.clone(),
                    content: name.as_str().to_string(),
                    order: order.0,
                    status: *status,
                    priority: priority.copied(),
                    source_item_id: source_item_id.map(|value| value.0.clone()),
                });
            }
            items.sort_by_key(|item| item.order);
            return Some(PlanSnapshot {
                id: plan_id.0.clone(),
                revision: revision.0,
                updated_at: updated_at.0,
                provider: source.map(|v| v.provider.clone()).unwrap_or_default(),
                items,
            });
        }
        None
    }

    pub(super) fn normalize(entries: &[PlanEntryUpdate]) -> Vec<PlanEntryUpdate> {
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            let content = entry.content.trim();
            if content.is_empty() {
                continue;
            }
            let source_item_id = entry
                .source_item_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            items.push(PlanEntryUpdate {
                content: content.to_string(),
                status: entry.status,
                priority: entry.priority,
                source_item_id,
            });
        }
        items
    }
}

#[derive(SystemParam)]
pub struct PlanChanges<'w, 's> {
    changed_plans: Query<'w, 's, (), Or<(Added<Plan>, Changed<PlanRevision>, Changed<Children>)>>,
    changed_items: Query<
        'w,
        's,
        (),
        Or<(
            Added<PlanItem>,
            Changed<PlanItemStatus>,
            Changed<Order>,
            Changed<Name>,
        )>,
    >,
    removed_plans: RemovedComponents<'w, 's, Plan>,
    removed_items: RemovedComponents<'w, 's, PlanItem>,
}

impl PlanChanges<'_, '_> {
    pub fn is_dirty(&mut self) -> bool {
        let mut dirty = !self.changed_plans.is_empty() || !self.changed_items.is_empty();
        dirty |= self.removed_plans.read().count() > 0;
        dirty |= self.removed_items.read().count() > 0;
        dirty
    }

    pub(super) fn summarize(revision: u64, items: &[PlanEntryUpdate]) -> PlanSummary {
        let mut completed = 0u32;
        let mut in_progress = None;
        let mut pending = None;
        for item in items {
            match item.status {
                PlanItemStatus::Completed => completed += 1,
                PlanItemStatus::InProgress if in_progress.is_none() => {
                    in_progress = Some(item.content.clone());
                }
                PlanItemStatus::Pending if pending.is_none() => {
                    pending = Some(item.content.clone());
                }
                _ => {}
            }
        }
        PlanSummary {
            revision,
            completed,
            total: items.len() as u32,
            current_item: in_progress.or(pending),
        }
    }
}

pub(super) fn derive(
    sessions: Query<(Entity, Option<&Children>, Option<&PlanSummary>), With<Session>>,
    plans: Query<(&PlanRevision, Option<&Children>), With<Plan>>,
    items: Query<(&Name, &Order, &PlanItemStatus), With<PlanItem>>,
    mut changes: PlanChanges,
    mut commands: Commands,
) {
    if !changes.is_dirty() {
        return;
    }
    for (session_entity, children, current_summary) in &sessions {
        let plan_entry = children
            .into_iter()
            .flat_map(|c| c.iter())
            .find_map(|child| plans.get(child).ok());
        let Some((revision, plan_children)) = plan_entry else {
            if current_summary.is_some() {
                commands.entity(session_entity).remove::<PlanSummary>();
            }
            continue;
        };
        let mut ordered = Vec::new();
        for item_entity in plan_children.into_iter().flat_map(|c| c.iter()) {
            let Ok((name, order, status)) = items.get(item_entity) else {
                continue;
            };
            ordered.push((
                order.0,
                PlanEntryUpdate {
                    content: name.as_str().to_string(),
                    status: *status,
                    priority: None,
                    source_item_id: None,
                },
            ));
        }
        ordered.sort_by_key(|(order, _)| *order);
        let entries: Vec<_> = ordered.into_iter().map(|(_, entry)| entry).collect();
        let summary = PlanChanges::summarize(revision.0, &entries);
        if current_summary != Some(&summary) {
            commands.entity(session_entity).insert(summary);
        }
    }
}
