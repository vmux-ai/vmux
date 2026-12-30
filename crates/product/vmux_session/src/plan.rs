use std::collections::HashMap;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
#[cfg(feature = "app")]
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemSnapshot, PlanItemStatus, PlanSnapshot, PlanSummary,
    SessionId,
};
pub use vmux_contract::session::plan::{
    Plan, PlanCommitted, PlanId, PlanItem, PlanItemId, PlanRevision, PlanRuntimeBinding, PlanSet,
    PlanSource, PlanSourceItemId, PlanUpdateReceived,
};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::{CreatedAt, Order, UnixMillis, UpdatedAt};
#[cfg(feature = "app")]
use vmux_transport::ServiceConnected;

use crate::{Document, DocumentKind, Session};

#[cfg(test)]
mod tests;

pub struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlanChangeRevision>()
            .add_message::<PlanUpdateReceived>()
            .add_message::<PlanCommitted>()
            .add_plugins((
                WorkspaceStoredPlugin::<Plan>::default(),
                WorkspaceStoredPlugin::<PlanId>::default(),
                WorkspaceStoredPlugin::<PlanRevision>::default(),
                WorkspaceStoredPlugin::<PlanSource>::default(),
                WorkspaceStoredPlugin::<PlanItem>::default(),
                WorkspaceStoredPlugin::<PlanItemId>::default(),
                WorkspaceStoredPlugin::<PlanItemStatus>::default(),
                WorkspaceStoredPlugin::<PlanItemPriority>::default(),
                WorkspaceStoredPlugin::<PlanSourceItemId>::default(),
                WorkspaceStoredPlugin::<Document>::default(),
                WorkspaceStoredPlugin::<DocumentKind>::default(),
                WorkspaceStoredPlugin::<CreatedAt>::default(),
                WorkspaceStoredPlugin::<UpdatedAt>::default(),
                WorkspaceStoredPlugin::<Order>::default(),
            ))
            .add_observer(apply_update)
            .add_observer(sync_items)
            .add_systems(
                PostUpdate,
                (track_changes, derive)
                    .chain()
                    .in_set(PlanSet)
                    .after(crate::model::CanonicalizeSet),
            );
        #[cfg(feature = "app")]
        app.add_systems(
            Update,
            (reset_runtime_bindings, ApplyDeferred, coalesce).chain(),
        );
        #[cfg(not(feature = "app"))]
        app.add_systems(Update, coalesce);
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct PlanSnapshotProjection(pub PlanSnapshot);

#[derive(Resource, Default)]
pub(crate) struct PlanChangeRevision {
    pub(crate) current: u64,
    pub(crate) derive_seen: u64,
    pub(crate) detail_seen: u64,
}

#[derive(EntityEvent)]
struct ApplyPlanUpdate {
    #[event_target]
    session: Entity,
    session_id: SessionId,
    source: PlanSource,
    entries: Vec<PlanEntryUpdate>,
}

#[cfg(feature = "app")]
fn reset_runtime_bindings(
    _connected: Populated<(), Added<ServiceConnected>>,
    bindings: Populated<Entity, (With<Session>, With<PlanRuntimeBinding>)>,
    mut commands: Commands,
) {
    for entity in &bindings {
        commands.entity(entity).remove::<PlanRuntimeBinding>();
    }
}

fn coalesce(
    mut updates: PopulatedMessageReader<PlanUpdateReceived>,
    mut sessions: Query<(Entity, &SessionId, Option<&mut PlanRuntimeBinding>), With<Session>>,
    mut commands: Commands,
) {
    let mut slots: HashMap<String, usize> = HashMap::new();
    let mut winners: Vec<(&PlanUpdateReceived, u64)> = Vec::new();
    for update in updates.read() {
        let current_gen = if let Some(&idx) = slots.get(&update.session.0) {
            winners[idx].1
        } else {
            let Some((_, _, binding)) = sessions.iter().find(|(_, id, _)| id.0 == update.session.0)
            else {
                continue;
            };
            binding.map_or(0, |b| b.generation)
        };
        if update.generation > 0 && update.generation < current_gen {
            continue;
        }
        let next_gen = current_gen.max(update.generation);
        if let Some(&idx) = slots.get(&update.session.0) {
            winners[idx] = (update, next_gen);
        } else {
            slots.insert(update.session.0.clone(), winners.len());
            winners.push((update, next_gen));
        }
    }
    for (update, generation) in winners {
        let Some((session_entity, session_id, binding)) = sessions
            .iter_mut()
            .find(|(_, id, _)| id.0 == update.session.0)
        else {
            continue;
        };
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
        let mut normalized = Vec::with_capacity(update.entries.len());
        for entry in &update.entries {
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
            normalized.push(PlanEntryUpdate {
                content: content.to_string(),
                status: entry.status,
                priority: entry.priority,
                source_item_id,
            });
        }
        commands.trigger(ApplyPlanUpdate {
            session: session_entity,
            session_id: session_id.clone(),
            source: update.source.clone(),
            entries: normalized,
        });
    }
}

#[derive(EntityEvent)]
struct SyncPlanItems {
    #[event_target]
    session: Entity,
    plan_entity: Entity,
    session_id: SessionId,
    revision: u64,
    now: i64,
    provider: String,
    entries: Vec<PlanEntryUpdate>,
}

fn apply_update(
    event: On<ApplyPlanUpdate>,
    sessions: Query<Option<&Children>, With<Session>>,
    mut plans: Query<
        (
            Entity,
            &mut PlanRevision,
            &mut UpdatedAt,
            &mut PlanSource,
            Option<&Children>,
        ),
        With<Plan>,
    >,
    items: Query<
        (
            Entity,
            &Name,
            &Order,
            &PlanItemStatus,
            Option<&PlanItemPriority>,
            Option<&PlanSourceItemId>,
        ),
        With<PlanItem>,
    >,
    mut commands: Commands,
) {
    let Ok(children) = sessions.get(event.session) else {
        return;
    };
    let existing_plan = children
        .into_iter()
        .flat_map(|c| c.iter())
        .find(|child| plans.contains(*child));
    if event.entries.is_empty() {
        if let Some(plan_entity) = existing_plan {
            commands.entity(plan_entity).despawn();
            commands
                .entity(event.session)
                .remove::<(PlanSummary, PlanSnapshotProjection)>();
            commands.write_message(PlanCommitted {
                session: event.session_id.clone(),
                revision: 0,
                cleared: true,
            });
        }
        return;
    }
    let now = UnixMillis::now().0;
    let (plan_entity, next_revision, provider) = if let Some(plan_entity) = existing_plan {
        let Ok((_, mut rev, mut updated, mut source, plan_children)) = plans.get_mut(plan_entity)
        else {
            return;
        };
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
        let existing: Vec<_> = ordered.into_iter().map(|(_, entry)| entry).collect();
        if existing == event.entries {
            return;
        }
        rev.0 += 1;
        updated.0 = now;
        if !event.source.provider.is_empty() {
            *source = event.source.clone();
        }
        for entity in old {
            commands.entity(entity).despawn();
        }
        (plan_entity, rev.0, source.provider.clone())
    } else {
        let plan_entity = commands
            .spawn((
                Plan,
                PlanId(format!("plan:{}", event.session_id.0)),
                Document,
                DocumentKind::Plan,
                PlanRevision(1),
                event.source.clone(),
                CreatedAt(now),
                UpdatedAt(now),
                ChildOf(event.session),
            ))
            .id();
        (plan_entity, 1, event.source.provider.clone())
    };
    commands.trigger(SyncPlanItems {
        session: event.session,
        plan_entity,
        session_id: event.session_id.clone(),
        revision: next_revision,
        now,
        provider,
        entries: event.entries.clone(),
    });
}

fn sync_items(event: On<SyncPlanItems>, mut commands: Commands) {
    let mut snapshot_items = Vec::with_capacity(event.entries.len());
    let (mut completed, mut in_progress, mut pending) = (0u32, None, None);
    for (index, item) in event.entries.iter().enumerate() {
        let order = index as u32;
        let item_id = match &item.source_item_id {
            Some(source_id) => format!("plan:{}:item:{source_id}", event.session_id.0),
            None => format!(
                "plan:{}:rev:{}:item:{order}",
                event.session_id.0, event.revision
            ),
        };
        let mut spawned = commands.spawn((
            PlanItem,
            PlanItemId(item_id.clone()),
            Name::new(item.content.clone()),
            Order(order),
            item.status,
            ChildOf(event.plan_entity),
        ));
        if let Some(priority) = item.priority {
            spawned.insert(priority);
        }
        if let Some(source_item_id) = &item.source_item_id {
            spawned.insert(PlanSourceItemId(source_item_id.clone()));
        }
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
        snapshot_items.push(PlanItemSnapshot {
            id: item_id,
            content: item.content.clone(),
            order,
            status: item.status,
            priority: item.priority,
            source_item_id: item.source_item_id.clone(),
        });
    }
    commands.entity(event.session).insert((
        PlanSummary {
            revision: event.revision,
            completed,
            total: event.entries.len() as u32,
            current_item: in_progress.or(pending),
        },
        PlanSnapshotProjection(PlanSnapshot {
            id: format!("plan:{}", event.session_id.0),
            revision: event.revision,
            updated_at: event.now,
            provider: event.provider.clone(),
            items: snapshot_items,
        }),
    ));
    commands.write_message(PlanCommitted {
        session: event.session_id.clone(),
        revision: event.revision,
        cleared: false,
    });
}

fn track_changes(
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
    mut revision: ResMut<PlanChangeRevision>,
) {
    let mut dirty = !changed_plans.is_empty() || !changed_items.is_empty();
    dirty |= removed_plans.read().count() > 0;
    dirty |= removed_items.read().count() > 0;
    if dirty {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn derive(
    mut revision: ResMut<PlanChangeRevision>,
    sessions: Query<
        (
            Entity,
            Option<&Children>,
            Option<&PlanSummary>,
            Option<&PlanSnapshotProjection>,
        ),
        With<Session>,
    >,
    plans: Query<
        (
            &PlanId,
            &PlanRevision,
            &UpdatedAt,
            Option<&PlanSource>,
            Option<&Children>,
        ),
        With<Plan>,
    >,
    items: Query<
        (
            &PlanItemId,
            &Name,
            &Order,
            &PlanItemStatus,
            Option<&PlanItemPriority>,
            Option<&PlanSourceItemId>,
        ),
        With<PlanItem>,
    >,
    mut commands: Commands,
) {
    if revision.derive_seen == revision.current {
        return;
    }
    revision.derive_seen = revision.current;
    for (session_entity, children, current_summary, current_snapshot) in &sessions {
        let plan_entry = children
            .into_iter()
            .flat_map(|c| c.iter())
            .find_map(|child| plans.get(child).ok());
        let Some((plan_id, plan_rev, updated_at, source, plan_children)) = plan_entry else {
            if current_summary.is_some() || current_snapshot.is_some() {
                commands
                    .entity(session_entity)
                    .remove::<(PlanSummary, PlanSnapshotProjection)>();
            }
            continue;
        };
        let mut snapshot_items = Vec::new();
        for item_entity in plan_children.into_iter().flat_map(|c| c.iter()) {
            let Ok((item_id, name, order, status, priority, source_item_id)) =
                items.get(item_entity)
            else {
                continue;
            };
            snapshot_items.push(PlanItemSnapshot {
                id: item_id.0.clone(),
                content: name.as_str().to_string(),
                order: order.0,
                status: *status,
                priority: priority.copied(),
                source_item_id: source_item_id.map(|value| value.0.clone()),
            });
        }
        snapshot_items.sort_by_key(|item| item.order);
        let (mut completed, mut in_progress, mut pending) = (0u32, None, None);
        for item in &snapshot_items {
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
        let summary = PlanSummary {
            revision: plan_rev.0,
            completed,
            total: snapshot_items.len() as u32,
            current_item: in_progress.or(pending),
        };
        let snapshot = PlanSnapshotProjection(PlanSnapshot {
            id: plan_id.0.clone(),
            revision: plan_rev.0,
            updated_at: updated_at.0,
            provider: source.map(|v| v.provider.clone()).unwrap_or_default(),
            items: snapshot_items,
        });
        if current_summary != Some(&summary) {
            commands.entity(session_entity).insert(summary);
        }
        if current_snapshot != Some(&snapshot) {
            commands.entity(session_entity).insert(snapshot);
        }
    }
}
