use std::collections::HashMap;

use bevy::ecs::system::Commands;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use vmux_ecs::{OperationTarget, OperationTargetRevision};
use vmux_ecs::{Order, PageOpenRequest};

use crate::TerminalLayoutSpawnRequest;
use crate::protocol::{LayoutSnapshot, NodeKind};
use crate::snapshot::LayoutSnapshotQuery;

use super::archive::TabArchiveLayout;
use current::CurrentLayout;
use mutation::Topology;

mod current;
mod intent;
mod mutation;

pub(super) struct LayoutApplyPlugin;

impl Plugin for LayoutApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LayoutApplyRequest>()
            .add_message::<LayoutApplyResponse>()
            .add_message::<LayoutApplyCancelRequest>()
            .add_message::<LayoutSnapshotRequest>()
            .add_message::<LayoutSnapshotResponse>()
            .add_message::<TerminalLayoutSpawnRequest>()
            .add_message::<PageOpenRequest>()
            .add_systems(Update, accept.in_set(Accept))
            .add_systems(Update, cancel.after(Accept).before(Commit))
            .add_systems(Update, commit.in_set(Commit).after(Accept))
            .add_systems(
                Update,
                respond
                    .in_set(Respond)
                    .after(Commit)
                    .after(crate::stack::ComputeFocusSet),
            )
            .add_systems(Update, serve_snapshot_requests);
        app.configure_sets(
            Update,
            Commit.before(crate::active::ActiveSystemSet::Descendants),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Accept;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Commit;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Respond;

#[derive(Message, Clone)]
pub struct LayoutApplyRequest {
    pub request_id: [u8; 16],
    pub snapshot: LayoutSnapshot,
}

#[derive(Message, Clone)]
pub struct LayoutApplyResponse {
    pub request_id: [u8; 16],
    pub result: Result<LayoutSnapshot, String>,
}

#[derive(Message, Clone, Copy)]
pub struct LayoutApplyCancelRequest {
    pub request_id: [u8; 16],
}

#[derive(Message, Clone)]
pub struct LayoutSnapshotRequest {
    pub request_id: [u8; 16],
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[derive(Message, Clone)]
pub struct LayoutSnapshotResponse {
    pub request_id: [u8; 16],
    pub snapshot: LayoutSnapshot,
}

#[derive(Component, Clone)]
struct Reconcile {
    request_id: [u8; 16],
    snapshot: LayoutSnapshot,
}

#[derive(Component)]
struct Completed(Result<(), String>);

fn accept(
    mut reader: MessageReader<LayoutApplyRequest>,
    layout: CurrentLayout,
    mut commands: Commands,
) {
    for (index, request) in reader.read().enumerate() {
        let intent = Reconcile {
            request_id: request.request_id,
            snapshot: request.snapshot.clone(),
        };
        let scope = layout.scope();
        let mut operation = commands.spawn((intent, Order(index as u32)));
        match scope {
            Ok(scope) => {
                operation.insert(OperationTargetRevision(layout.revision(scope)));
                if let Some(scope) = scope {
                    operation.insert(OperationTarget::new(scope));
                }
            }
            Err(error) => {
                operation.insert(Completed(Err(error)));
            }
        }
    }
}

fn cancel(
    mut requests: MessageReader<LayoutApplyCancelRequest>,
    operations: Query<(Entity, &Reconcile), Without<Completed>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, intent) in &operations {
            if intent.request_id == request.request_id {
                commands
                    .entity(entity)
                    .insert(Completed(Err("update_layout: canceled".into())));
            }
        }
    }
}

fn commit(
    world: &mut World,
    operations: &mut QueryState<(Entity, &Order), (With<Reconcile>, Without<Completed>)>,
    params: &mut SystemState<(CurrentLayout, TabArchiveLayout, Topology)>,
) {
    let mut pending = Vec::new();
    for (entity, order) in operations.iter(world) {
        pending.push((order.0, entity));
    }
    pending.sort_by_key(|(order, _)| *order);
    for (_, entity) in pending {
        let intent = world.get::<Reconcile>(entity).unwrap().clone();
        let scope = world
            .get::<OperationTarget>(entity)
            .map(|target| target.entity());
        let revision = *world.get::<OperationTargetRevision>(entity).unwrap();
        let (validated, previous) = {
            let (layout, _, _) = params.get_mut(world).unwrap();
            (
                layout.preflight(&intent, scope, revision),
                layout.entities(scope),
            )
        };
        let (retained, roots) = match validated {
            Ok(retained) => retained,
            Err(error) => {
                world.entity_mut(entity).insert(Completed(Err(error)));
                continue;
            }
        };
        {
            let (layout, archive, mut topology) = params.get_mut(world).unwrap();
            for &target in &previous {
                if !retained.contains(&target) && layout.is_stack(target) {
                    archive.capture_stack(target, &mut topology.commands);
                }
            }
        }
        params.apply(world);
        world.flush();
        for &target in &retained {
            world.entity_mut(target).remove::<ChildOf>();
        }
        let mut active = None;
        let all_tabs;
        {
            let (_, _, mut topology) = params.get_mut(world).unwrap();
            let window = topology.window(scope);
            let mut tabs = Vec::new();
            for tab in &intent.snapshot.tabs {
                let target = topology.tab(tab, scope);
                let (root, zoomed, hidden) =
                    topology.node(&tab.root, target, roots.get(&target).copied(), true, window);
                topology.children(target, &[root]);
                topology.zoom(target, zoomed, hidden);
                tabs.push(target);
                if tab.is_active {
                    active = Some(target);
                }
            }
            if let Some(scope) = scope {
                topology.children(scope, &tabs);
            }
            all_tabs = tabs;
        }
        params.apply(world);
        world.flush();
        for target in previous.into_iter().rev() {
            if !retained.contains(&target) && world.get_entity(target).is_ok() {
                world.despawn(target);
            }
        }
        ApplyActivation {
            active,
            all_tabs,
            focused: intent.snapshot.focused.clone(),
        }
        .apply(world);
        {
            let (_, _, mut topology) = params.get_mut(world).unwrap();
            topology.focus(&intent.snapshot.focused);
        }
        params.apply(world);
        world.flush();
        world.entity_mut(entity).insert(Completed(Ok(())));
    }
}

struct ApplyActivation {
    active: Option<Entity>,
    all_tabs: Vec<Entity>,
    focused: crate::protocol::Focus,
}

impl Command for ApplyActivation {
    type Out = ();

    fn apply(self, world: &mut World) {
        let now = vmux_history::LastActivatedAt::now();
        if let Some(active) = self.active {
            for tab in self.all_tabs {
                if tab != active
                    && let Ok(mut entity_mut) = world.get_entity_mut(tab)
                {
                    entity_mut.remove::<(vmux_ecs::Active, crate::presentation::Transition)>();
                }
            }
            if let Ok(mut entity_mut) = world.get_entity_mut(active) {
                let changed = !entity_mut.contains::<vmux_ecs::Active>();
                entity_mut.remove::<crate::presentation::Transition>();
                entity_mut.insert((vmux_ecs::Active, now));
                if changed {
                    entity_mut.insert(crate::presentation::TransitionRollback);
                }
            }
            world.trigger(vmux_ecs::ActivateRequest { entity: active });
        }
        for id in [
            self.focused.tab.as_deref(),
            self.focused.pane.as_deref(),
            self.focused.stack.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok((_, target)) = intent::NodeIdParser(id).parse()
                && let Ok(mut entity_mut) = world.get_entity_mut(target)
            {
                entity_mut.insert(now);
            }
        }
    }
}

fn respond(
    operations: Query<(Entity, &Reconcile, &Completed)>,
    snapshot_query: LayoutSnapshotQuery,
    focused: crate::stack::FocusedStack,
    mut writer: MessageWriter<LayoutApplyResponse>,
    mut commands: Commands,
) {
    for (entity, intent, completed) in &operations {
        let result = match &completed.0 {
            Ok(()) => Ok(snapshot_query.build(&focused, None)),
            Err(error) => Err(error.clone()),
        };
        writer.write(LayoutApplyResponse {
            request_id: intent.request_id,
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn serve_snapshot_requests(
    mut reader: MessageReader<LayoutSnapshotRequest>,
    snapshot_query: LayoutSnapshotQuery,
    focused: crate::stack::FocusedStack,
    process_ids: Query<(&vmux_ecs::ProcessId, &ChildOf)>,
    space_hierarchy: crate::space::SpaceHierarchy,
    active_space_q: Query<Entity, (With<crate::space::Space>, With<vmux_ecs::Active>)>,
    mut writer: MessageWriter<LayoutSnapshotResponse>,
) {
    let pid_by_stack: HashMap<u64, String> = process_ids
        .iter()
        .map(|(pid, co)| (co.parent().to_bits(), pid.to_string()))
        .collect();
    for request in reader.read() {
        let self_stack = request.anchor.and_then(|anchor| {
            process_ids
                .iter()
                .find(|(pid, _)| **pid == anchor)
                .map(|(_, co)| co.parent())
        });
        let target_space = self_stack
            .and_then(|stack| space_hierarchy.get(stack))
            .or_else(|| active_space_q.iter().next());
        let mut snapshot = snapshot_query.build(&focused, self_stack);
        if let Some(target) = target_space {
            snapshot.tabs.retain(|tab| {
                tab.id
                    .as_deref()
                    .and_then(|id| NodeKind::parse_id(id).ok())
                    .map(|(_, bits)| space_hierarchy.get(Entity::from_bits(bits)) == Some(target))
                    .unwrap_or(true)
            });
        }
        for tab in &mut snapshot.tabs {
            snapshot_query.fill_process_ids(&mut tab.root, &pid_by_stack);
        }
        writer.write(LayoutSnapshotResponse {
            request_id: request.request_id,
            snapshot,
        });
    }
}

#[cfg(test)]
mod tests;
