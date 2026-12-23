use std::collections::HashMap;

use bevy::ecs::system::Commands;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use vmux_api::protocol::ResolvedTarget;
use vmux_api::target::TargetSpec;
use vmux_ecs::{OperationTarget, OperationTargetRevision};
use vmux_ecs::{Order, PageOpenRequest};

use crate::TerminalLayoutSpawnRequest;
use crate::protocol::{LayoutSnapshot, NodeKind};
use crate::snapshot::LayoutSnapshotQuery;
use crate::target::LayoutTargets;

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
    pub space_id: Option<String>,
    pub target: Option<String>,
}

#[derive(Message, Clone)]
pub struct LayoutSnapshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<LayoutSnapshot, String>,
    pub resolved: Option<ResolvedTarget>,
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
        let now = vmux_ecs::LastActivatedAt::now();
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
    targets: LayoutTargets,
    process_ids: Query<(&vmux_ecs::ProcessId, &ChildOf)>,
    space_hierarchy: crate::space::SpaceHierarchy,
    spaces: Query<
        (Entity, &crate::space::SpaceId, Has<vmux_ecs::Active>),
        With<crate::space::Space>,
    >,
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
        let (target_space, resolved_target) = if let Some(raw_target) = request
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match TargetSpec::parse(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| targets.resolve(&spec, request.anchor))
            {
                Ok(resolved) => (resolved.space, Some(ResolvedTarget::from(&resolved))),
                Err(error) => {
                    writer.write(LayoutSnapshotResponse {
                        request_id: request.request_id,
                        result: Err(error),
                        resolved: None,
                    });
                    continue;
                }
            }
        } else if let Some(requested) = request.space_id.as_deref() {
            let found = spaces
                .iter()
                .find(|(_, id, _)| id.0 == requested)
                .or_else(|| {
                    spaces
                        .iter()
                        .find(|(_, id, _)| id.0.eq_ignore_ascii_case(requested))
                });
            let Some((entity, _, _)) = found else {
                writer.write(LayoutSnapshotResponse {
                    request_id: request.request_id,
                    result: Err(format!("target space not found: {requested}")),
                    resolved: None,
                });
                continue;
            };
            (Some(entity), None)
        } else {
            let space = self_stack
                .and_then(|stack| space_hierarchy.get(stack))
                .or_else(|| {
                    spaces
                        .iter()
                        .find_map(|(entity, _, active)| active.then_some(entity))
                });
            (space, None)
        };
        let mut snapshot = snapshot_query.build(&focused, self_stack);
        if let Some(target) = target_space {
            snapshot.space_id = spaces.get(target).ok().map(|(_, id, _)| id.0.clone());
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
            result: Ok(snapshot),
            resolved: resolved_target,
        });
    }
}

#[cfg(test)]
mod tests;
