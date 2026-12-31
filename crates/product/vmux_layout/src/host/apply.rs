use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_ecs::system::SystemState;
use vmux_api::protocol::ResolvedTarget;
use vmux_ecs::{OperationTarget, OperationTargetRevision};
use vmux_ecs::{Order, PageOpenRequest};

use crate::TerminalLayoutSpawnRequest;
use crate::protocol::{LayoutSnapshot, NodeKind};
use crate::snapshot::{BuiltLayoutSnapshot, LayoutSnapshotTask, SnapshotPlugin};

use super::archive::CaptureStack;
use current::CurrentLayout;
use mutation::{ApplyLayoutFocus, ApplyLayoutTabs};

mod current;
mod intent;
mod mutation;

pub(super) struct LayoutApplyPlugin;

impl Plugin for LayoutApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SnapshotPlugin)
            .add_message::<LayoutApplyRequest>()
            .add_message::<LayoutApplyResponse>()
            .add_message::<LayoutApplyCancelRequest>()
            .add_message::<LayoutSnapshotRequest>()
            .add_message::<LayoutSnapshotResponse>()
            .add_message::<TerminalLayoutSpawnRequest>()
            .add_message::<PageOpenRequest>()
            .add_systems(Update, accept.in_set(Accept))
            .add_systems(Update, cancel.after(Accept).before(Commit))
            .add_systems(Update, commit.in_set(Commit).after(Accept))
            .configure_sets(
                Update,
                (
                    ApplyResponseSet::Prepare,
                    ApplyResponseSet::Build,
                    ApplyResponseSet::Finish,
                )
                    .chain()
                    .in_set(Respond)
                    .after(Commit)
                    .after(crate::stack::ComputeFocusSet),
            )
            .add_systems(
                Update,
                (prepare_responses, ApplyDeferred)
                    .chain()
                    .in_set(ApplyResponseSet::Prepare),
            )
            .add_systems(Update, finish_responses.in_set(ApplyResponseSet::Finish));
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ApplyResponseSet {
    Prepare,
    Build,
    Finish,
}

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
    mut reader: PopulatedMessageReader<LayoutApplyRequest>,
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
    mut requests: PopulatedMessageReader<LayoutApplyCancelRequest>,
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
    params: &mut SystemState<(CurrentLayout, crate::window::WindowHierarchy)>,
) {
    let mut pending = Vec::new();
    for (entity, order) in operations.iter(world) {
        pending.push((order.0, entity));
    }
    if pending.is_empty() {
        return;
    }
    pending.sort_by_key(|(order, _)| *order);
    for (_, entity) in pending {
        let Some(intent) = world.get::<Reconcile>(entity).cloned() else {
            continue;
        };
        let scope = world
            .get::<OperationTarget>(entity)
            .map(|target| target.entity());
        let Some(revision) = world.get::<OperationTargetRevision>(entity).copied() else {
            world.entity_mut(entity).insert(Completed(Err(
                "update_layout: missing layout revision".into(),
            )));
            continue;
        };
        let (validated, previous) = match params.get_mut(world) {
            Ok((layout, _)) => (
                layout.preflight(&intent, scope, revision),
                layout.entities(scope),
            ),
            Err(_) => {
                world.entity_mut(entity).insert(Completed(Err(
                    "update_layout: layout state unavailable".into(),
                )));
                continue;
            }
        };
        let (retained, roots) = match validated {
            Ok(retained) => retained,
            Err(error) => {
                world.entity_mut(entity).insert(Completed(Err(error)));
                continue;
            }
        };
        let (to_capture, window) = match params.get_mut(world) {
            Ok((layout, windows)) => {
                let to_capture: Vec<Entity> = previous
                    .iter()
                    .copied()
                    .filter(|target| !retained.contains(target) && layout.is_stack(*target))
                    .collect();
                (to_capture, scope.and_then(|scope| windows.get(scope)))
            }
            Err(_) => {
                world.entity_mut(entity).insert(Completed(Err(
                    "update_layout: layout state unavailable".into(),
                )));
                continue;
            }
        };
        for target in to_capture {
            CaptureStack { stack: target }.apply(world);
        }
        world.flush();
        for &target in &retained {
            world.entity_mut(target).remove::<ChildOf>();
        }
        let (active, all_tabs) = match (ApplyLayoutTabs {
            tabs: intent.snapshot.tabs.clone(),
            scope,
            window,
            roots,
        })
        .apply(world)
        {
            Ok(applied) => applied,
            Err(error) => {
                world.entity_mut(entity).insert(Completed(Err(error)));
                continue;
            }
        };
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
        ApplyLayoutFocus(intent.snapshot.focused.clone()).apply(world);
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
        let now = vmux_ecs::LastActivatedAt(vmux_ecs::UnixMillis::now().0);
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
            if let Ok((_, target)) = <(NodeKind, Entity)>::try_from(intent::NodeIdParser(id))
                && let Ok(mut entity_mut) = world.get_entity_mut(target)
            {
                entity_mut.insert(now);
            }
        }
    }
}

fn prepare_responses(
    operations: Populated<(Entity, &Reconcile, &Completed), Without<LayoutSnapshotTask>>,
    mut writer: MessageWriter<LayoutApplyResponse>,
    mut commands: Commands,
) {
    for (entity, intent, completed) in &operations {
        match &completed.0 {
            Ok(()) => {
                commands
                    .entity(entity)
                    .insert(LayoutSnapshotTask { self_stack: None });
            }
            Err(error) => {
                writer.write(LayoutApplyResponse {
                    request_id: intent.request_id,
                    result: Err(error.clone()),
                });
                commands.entity(entity).despawn();
            }
        }
    }
}

fn finish_responses(
    ready: Populated<(Entity, &Reconcile, &BuiltLayoutSnapshot)>,
    mut writer: MessageWriter<LayoutApplyResponse>,
    mut commands: Commands,
) {
    for (entity, intent, snapshot) in &ready {
        writer.write(LayoutApplyResponse {
            request_id: intent.request_id,
            result: Ok(snapshot.0.clone()),
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
