use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
#[cfg(feature = "app")]
use bevy_ecs::schedule::ApplyDeferred;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanSummary, SessionId,
};
#[cfg(feature = "app")]
use vmux_ecs::service::ServiceConnected;
use vmux_ecs::store::WorkspaceStoredPlugin;
use vmux_ecs::{CreatedAt, Order, UnixMillis, UpdatedAt};

use crate::{Document, DocumentKind, Session};

pub use projection::{PlanChanges, PlanProjection};

mod apply;
mod projection;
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
            .add_systems(
                PostUpdate,
                derive.in_set(PlanSet).after(crate::model::CanonicalizeSet),
            );
        #[cfg(feature = "app")]
        app.add_systems(
            Update,
            (reset_runtime_bindings, ApplyDeferred, apply).chain(),
        );
        #[cfg(not(feature = "app"))]
        app.add_systems(Update, apply);
    }
}

#[cfg(feature = "app")]
fn reset_runtime_bindings(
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

fn apply(
    mut updates: MessageReader<PlanUpdateReceived>,
    mut committed: MessageWriter<PlanCommitted>,
    mut store: apply::PlanStore,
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
            let (old, existing) = apply::PlanStore::read_existing(&store.items, plan_children);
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
            apply::PlanStore::spawn_items(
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
            apply::PlanStore::spawn_items(
                &mut commands,
                plan_entity,
                &session_id.0,
                1,
                &normalized,
            );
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

fn derive(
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
