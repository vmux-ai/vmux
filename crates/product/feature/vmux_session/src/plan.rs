use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemSnapshot, PlanItemStatus, PlanSnapshot, PlanSummary,
    SessionId,
};
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::{CreatedAt, Order, UnixMillis, UpdatedAt};

use crate::{Document, DocumentKind, Session};

#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlanSet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct Plan;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanId(pub String);

#[derive(
    Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanRevision(pub u64);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanSource {
    pub provider: String,
    pub conversation_id: String,
    pub agent_scope: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanItem;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanItemId(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanSourceItemId(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanRuntimeBinding {
    pub generation: u64,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct PlanUpdateReceived {
    pub session: SessionId,
    pub generation: u64,
    pub source: PlanSource,
    pub entries: Vec<PlanEntryUpdate>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PlanCommitted {
    pub session: SessionId,
    pub revision: u64,
    pub cleared: bool,
}

pub struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlanUpdateReceived>()
            .add_message::<PlanCommitted>()
            .register_stored::<Plan>()
            .register_stored::<PlanId>()
            .register_stored::<PlanRevision>()
            .register_stored::<PlanSource>()
            .register_stored::<PlanItem>()
            .register_stored::<PlanItemId>()
            .register_stored::<PlanItemStatus>()
            .register_stored::<PlanItemPriority>()
            .register_stored::<PlanSourceItemId>()
            .register_stored::<Document>()
            .register_stored::<DocumentKind>()
            .register_stored::<CreatedAt>()
            .register_stored::<UpdatedAt>()
            .register_stored::<Order>()
            .add_systems(Update, apply)
            .add_systems(
                PostUpdate,
                derive.in_set(PlanSet).after(crate::model::CanonicalizeSet),
            );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NormalizedItem {
    content: String,
    order: u32,
    status: PlanItemStatus,
    priority: Option<PlanItemPriority>,
    source_item_id: Option<String>,
}

struct PlanNormalizer(());

impl PlanNormalizer {
    fn normalize(entries: &[PlanEntryUpdate]) -> Vec<NormalizedItem> {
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
            items.push(NormalizedItem {
                content: content.to_string(),
                order: items.len() as u32,
                status: entry.status,
                priority: entry.priority,
                source_item_id,
            });
        }
        items
    }

    fn summary(revision: u64, items: &[NormalizedItem]) -> PlanSummary {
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

    fn spawn_items(
        commands: &mut Commands,
        plan_entity: Entity,
        session_id: &str,
        revision: u64,
        items: &[NormalizedItem],
    ) {
        for item in items {
            let item_id = match &item.source_item_id {
                Some(source_id) => format!("plan:{session_id}:item:{source_id}"),
                None => format!("plan:{session_id}:rev:{revision}:item:{}", item.order),
            };
            let mut spawned = commands.spawn((
                PlanItem,
                PlanItemId(item_id),
                Name::new(item.content.clone()),
                Order(item.order),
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
}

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
        let children = children?;
        for child in children.iter() {
            let Ok((_, plan_id, revision, updated_at, source, plan_children)) =
                self.plans.get(child)
            else {
                continue;
            };
            let mut items = Vec::new();
            if let Some(plan_children) = plan_children {
                for item_entity in plan_children.iter() {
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
            }
            items.sort_by_key(|item| item.order);
            return Some(PlanSnapshot {
                id: plan_id.0.clone(),
                revision: revision.0,
                updated_at: updated_at.0,
                provider: source
                    .map(|value| value.provider.clone())
                    .unwrap_or_default(),
                items,
            });
        }
        None
    }

    fn existing_items(
        items_query: &Query<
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
    ) -> (Vec<Entity>, Vec<NormalizedItem>) {
        let mut entities = Vec::new();
        let mut items = Vec::new();
        for child in plan_children.into_iter().flat_map(|c| c.iter()) {
            let Ok((entity, name, order, status, priority, source)) = items_query.get(child) else {
                continue;
            };
            entities.push(entity);
            items.push(NormalizedItem {
                content: name.as_str().to_string(),
                order: order.0,
                status: *status,
                priority: priority.copied(),
                source_item_id: source.map(|value| value.0.clone()),
            });
        }
        items.sort_by_key(|item| item.order);
        (entities, items)
    }
}

#[derive(SystemParam)]
struct PlanStore<'w, 's> {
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
    items: Query<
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
    fn apply_update(
        &mut self,
        update: &PlanUpdateReceived,
        commands: &mut Commands,
    ) -> Option<PlanCommitted> {
        let (session_entity, session_id, children, binding) = self
            .sessions
            .iter_mut()
            .find(|(_, id, _, _)| id.0 == update.session.0)?;
        let session_id = session_id.clone();
        if update.generation > 0 {
            match binding {
                Some(b) if update.generation < b.generation => return None,
                Some(mut b) if update.generation > b.generation => b.generation = update.generation,
                Some(_) => {}
                None => {
                    commands.entity(session_entity).insert(PlanRuntimeBinding {
                        generation: update.generation,
                    });
                }
            }
        }
        let existing_plan = children
            .into_iter()
            .flat_map(|c| c.iter())
            .find(|child| self.plans.contains(*child));
        let normalized = PlanNormalizer::normalize(&update.entries);
        if normalized.is_empty() {
            commands.entity(existing_plan?).despawn();
            commands.entity(session_entity).remove::<PlanSummary>();
            return Some(PlanCommitted {
                session: session_id,
                revision: 0,
                cleared: true,
            });
        }
        let now = UnixMillis::now().0;
        let next_revision = if let Some(plan_entity) = existing_plan {
            let Ok((_, mut rev, mut updated, mut source, plan_children)) =
                self.plans.get_mut(plan_entity)
            else {
                return None;
            };
            let (old, existing) = PlanProjection::existing_items(&self.items, plan_children);
            if existing == normalized {
                return None;
            }
            rev.0 += 1;
            updated.0 = now;
            if !update.source.provider.is_empty() {
                *source = update.source.clone();
            }
            for entity in old {
                commands.entity(entity).despawn();
            }
            PlanNormalizer::spawn_items(commands, plan_entity, &session_id.0, rev.0, &normalized);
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
            PlanNormalizer::spawn_items(commands, plan_entity, &session_id.0, 1, &normalized);
            1
        };
        commands
            .entity(session_entity)
            .insert(PlanNormalizer::summary(next_revision, &normalized));
        Some(PlanCommitted {
            session: session_id,
            revision: next_revision,
            cleared: false,
        })
    }
}

fn apply(
    mut updates: MessageReader<PlanUpdateReceived>,
    mut committed: MessageWriter<PlanCommitted>,
    mut store: PlanStore,
    mut commands: Commands,
) {
    for update in updates.read() {
        if let Some(event) = store.apply_update(update, &mut commands) {
            committed.write(event);
        }
    }
}

fn derive(
    sessions: Query<(Entity, Option<&Children>, Option<&PlanSummary>), With<Session>>,
    plans: Query<(&PlanRevision, Option<&Children>), With<Plan>>,
    items: Query<(&Name, &Order, &PlanItemStatus), With<PlanItem>>,
    changed_plans: Query<(), Or<(Added<Plan>, Changed<PlanRevision>, Changed<Children>)>>,
    changed_items: Query<
        (),
        Or<(
            Added<PlanItem>,
            Changed<PlanItemStatus>,
            Changed<Order>,
            Changed<Name>,
        )>,
    >,
    mut removed_plans: RemovedComponents<Plan>,
    mut removed_items: RemovedComponents<PlanItem>,
    mut commands: Commands,
) {
    let dirty = !changed_plans.is_empty()
        || !changed_items.is_empty()
        || removed_plans.read().count() > 0
        || removed_items.read().count() > 0;
    if !dirty {
        return;
    }
    for (session_entity, children, current_summary) in &sessions {
        let plan_entry = children
            .into_iter()
            .flat_map(|children| children.iter())
            .find_map(|child| plans.get(child).ok());
        let Some((revision, plan_children)) = plan_entry else {
            if current_summary.is_some() {
                commands.entity(session_entity).remove::<PlanSummary>();
            }
            continue;
        };
        let mut normalized = Vec::new();
        if let Some(plan_children) = plan_children {
            for item_entity in plan_children.iter() {
                let Ok((name, order, status)) = items.get(item_entity) else {
                    continue;
                };
                normalized.push(NormalizedItem {
                    content: name.as_str().to_string(),
                    order: order.0,
                    status: *status,
                    priority: None,
                    source_item_id: None,
                });
            }
        }
        normalized.sort_by_key(|item| item.order);
        let summary = PlanNormalizer::summary(revision.0, &normalized);
        if current_summary != Some(&summary) {
            commands.entity(session_entity).insert(summary);
        }
    }
}
