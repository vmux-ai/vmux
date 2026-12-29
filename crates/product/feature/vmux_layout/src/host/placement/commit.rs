use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_contract::agent::AgentReply;
use vmux_ecs::{
    EntityTarget, EntityTargetOps, LastActivatedAt, OperationState, Order, PageMetadata,
    PageOpenRequest, PageOpenTarget,
};

use crate::host::command::LayoutRequestSet;
use crate::pane::{Pane, PaneSplitDirection};
use crate::stack::{Stack, StackBundle};

use super::fit::{SplitPane, TouchPane};
use super::query::Scope;
use super::{
    CreatedStack, OpenIntent, Pending, PlacementAdmissionSet, PlacementCommitSet, PlacementPolicy,
    PlacementStacks, PlacementStarting, PlacementTopology, PreviousNavigation, Routed, StackIntent,
    StackPlaced, Unplaced,
};

pub(super) struct PlacementCommitPlugin;

impl Plugin for PlacementCommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open)
            .add_observer(place)
            .configure_sets(
                Update,
                PlacementCommitSet.in_set(vmux_ecs::LayoutSet::PlacementCommit),
            )
            .configure_sets(
                PostUpdate,
                PlacementCommitSet.in_set(vmux_ecs::LayoutSet::PlacementCommit),
            )
            .add_systems(
                Update,
                commit
                    .in_set(PlacementCommitSet)
                    .in_set(LayoutRequestSet::Handle)
                    .after(PlacementAdmissionSet),
            )
            .add_systems(
                PostUpdate,
                commit
                    .in_set(PlacementCommitSet)
                    .before(crate::presentation::PresentationSettleSet)
                    .before(vmux_ecs::LayoutProjectionSet::Source),
            )
            .add_systems(PostUpdate, retire.after(PlacementCommitSet));
    }
}

#[derive(EntityEvent)]
struct CommitOpen {
    #[event_target]
    operation: Entity,
}

#[derive(EntityEvent)]
struct CommitStack {
    #[event_target]
    operation: Entity,
}

fn commit(world: &mut World, operations: &mut QueryState<(Entity, Option<&Order>), With<Pending>>) {
    let mut pending = Vec::new();
    for (entity, order) in operations.iter(world) {
        pending.push((order.map_or(u32::MAX, |order| order.0), entity));
    }
    pending.sort_by_key(|(order, entity)| (*order, entity.to_bits()));
    for (_, operation) in pending {
        if world.get_entity(operation).is_err() {
            continue;
        }
        world.trigger(PlacementStarting { operation });
        world.flush();
        if world.get_entity(operation).is_err() {
            continue;
        }
        if world.get::<OpenIntent>(operation).is_some() {
            world.trigger(CommitOpen { operation });
        } else if world.get::<StackIntent>(operation).is_some() {
            world.trigger(CommitStack { operation });
        }
        world.flush();
    }
}

struct FinishOpen {
    operation: Entity,
    request_id: Option<[u8; 16]>,
    error: Option<&'static str>,
    focus: Option<(Entity, Entity, Option<Entity>)>,
}

impl Command for FinishOpen {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some((stack, pane, tab)) = self.focus {
            let now = LastActivatedAt::now();
            for entity in [Some(stack), Some(pane), tab].into_iter().flatten() {
                if let Ok(mut target) = world.get_entity_mut(entity) {
                    target.insert(now);
                }
            }
        }
        if let Some(id) = self.request_id {
            let reply = AgentReply::new(AgentRequestId(id));
            world.write_message(match self.error {
                Some(message) => reply.response(AgentCommandResult::Error(message.into())),
                None => reply.ok(),
            });
        }
        if let Ok(entity) = world.get_entity_mut(self.operation) {
            entity.despawn();
        }
    }
}

struct RouteOpen {
    operation: Entity,
    stack: Entity,
    previous_navigation: Option<vmux_ecs::PageOpenId>,
    created: bool,
    new_stack: Option<(Entity, bool)>,
    focus: Option<(Entity, Option<Entity>)>,
    request: Option<(String, Option<[u8; 16]>)>,
}

impl Command for RouteOpen {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some((pane, focus)) = self.new_stack
            && let Ok(mut target) = world.get_entity_mut(self.stack)
        {
            let activity = focus
                .then(LastActivatedAt::now)
                .unwrap_or(LastActivatedAt(0));
            let url = self
                .request
                .as_ref()
                .map(|(u, _)| u.clone())
                .unwrap_or_default();
            target
                .insert((StackBundle::default(), activity, ChildOf(pane)))
                .insert(PageMetadata {
                    url,
                    ..Default::default()
                });
        }
        if let Some((pane, tab)) = self.focus {
            let now = LastActivatedAt::now();
            for entity in [Some(self.stack), Some(pane), tab].into_iter().flatten() {
                if let Ok(mut target) = world.get_entity_mut(entity) {
                    target.insert(now);
                }
            }
        }
        if let Some((url, request_id)) = self.request {
            world.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(self.stack),
                url,
                request_id,
            });
        }
        let stale: Vec<Entity> = world
            .query_filtered::<(Entity, &EntityTarget<Stack>), With<Routed>>()
            .iter(world)
            .filter_map(|(previous, target)| {
                (previous != self.operation && EntityTargetOps(*target).entity() == self.stack)
                    .then_some(previous)
            })
            .collect();
        for previous in stale {
            if let Ok(entity) = world.get_entity_mut(previous) {
                entity.despawn();
            }
        }
        if let Ok(mut entity) = world.get_entity_mut(self.operation) {
            entity.remove::<Pending>().insert((
                EntityTarget::<Stack>::new(self.stack),
                PreviousNavigation(self.previous_navigation),
                Routed,
            ));
            if self.created {
                entity.insert(CreatedStack);
            }
        }
    }
}

fn open(
    event: On<CommitOpen>,
    operations: Query<(&EntityTarget<Pane>, &Scope, &OpenIntent, &OperationState)>,
    topology: PlacementTopology,
    stacks: PlacementStacks,
    policy: PlacementPolicy,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((origin, scope, intent, state)) = operations.get(operation) else {
        return;
    };
    let anchor = EntityTargetOps(*origin).entity();
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(anchor, *scope)
    {
        commands.queue(FinishOpen {
            operation,
            request_id: intent.request_id,
            error: Some("placement source changed before commit"),
            focus: None,
        });
        return;
    }
    let reuse = stacks.reuse(
        anchor,
        &intent.url,
        intent.direction.is_none(),
        &topology,
        &policy,
    );
    let (stack, pane, requested, created, new_stack) = if let Some(stack) = reuse {
        let pane = topology.parent(stack).unwrap_or(anchor);
        let requested = policy.stack_url(stack, &stacks) != Some(intent.url.as_str());
        (stack, pane, requested, stacks.fresh(stack), None)
    } else {
        let before = matches!(
            intent.direction,
            Some(PaneDirection::Left | PaneDirection::Top)
        );
        let (mut pane, split_cmd) = match intent.direction {
            Some(dir) => match topology.sibling(anchor, dir) {
                Some(sibling) => (sibling, None),
                None => (
                    anchor,
                    SplitPane::try_from((anchor, anchor, Some(dir.into()), true, &topology)).ok(),
                ),
            },
            None => {
                let (dst, s) = policy.destination(anchor, &intent.url, &topology, &stacks);
                match s.map(|e| SplitPane::try_from((anchor, dst, e, false, &topology))) {
                    Some(Ok(cmd)) => (dst, Some(cmd)),
                    Some(Err(())) => (anchor, None),
                    None => (dst, None),
                }
            }
        };
        if let Some(mut cmd) = split_cmd {
            cmd.stacks = stacks.stacks(pane, &topology);
            cmd.focus = intent.focus;
            cmd.before = before;
            cmd.target = commands.spawn_empty().id();
            pane = cmd.target;
            commands.queue(cmd);
        } else if policy.placement(&intent.url).refresh {
            commands.queue(TouchPane(pane));
        }
        (
            commands.spawn_empty().id(),
            pane,
            true,
            true,
            Some((pane, intent.focus)),
        )
    };
    let focus_tab = topology.tab(pane).or_else(|| topology.tab(anchor));
    if !requested {
        commands.queue(FinishOpen {
            operation,
            request_id: intent.request_id,
            error: None,
            focus: intent.focus.then_some((stack, pane, focus_tab)),
        });
        return;
    }
    commands.queue(RouteOpen {
        operation,
        stack,
        previous_navigation: stacks.navigation(stack),
        created,
        new_stack,
        focus: intent.focus.then_some((pane, focus_tab)),
        request: Some((intent.url.clone(), intent.request_id)),
    });
}

fn place(
    event: On<CommitStack>,
    operations: Query<(
        &EntityTarget<Pane>,
        &EntityTarget<Stack>,
        &Scope,
        &StackIntent,
        &OperationState,
    )>,
    topology: PlacementTopology,
    stacks: PlacementStacks,
    policy: PlacementPolicy,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((origin, target, scope, intent, state)) = operations.get(operation) else {
        return;
    };
    let stack = EntityTargetOps(*target).entity();
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(EntityTargetOps(*origin).entity(), *scope)
        || !stacks.unadmitted(stack, &topology)
    {
        if stacks.stack_exists(stack) && topology.parent(stack).is_some() {
            commands.entity(stack).remove::<Unplaced>();
        }
        commands.entity(operation).remove::<Pending>();
        commands.trigger(StackPlaced {
            operation,
            stack,
            result: Err("placement source changed before commit".into()),
        });
        return;
    }
    let anchor = if intent.primary_anchor {
        policy.primary(EntityTargetOps(*origin).entity(), &topology, &stacks)
    } else {
        EntityTargetOps(*origin).entity()
    };
    let before = matches!(
        intent.direction,
        Some(PaneDirection::Left | PaneDirection::Top)
    );
    let (mut pane, split_cmd) = if let Some(direction) = intent.direction {
        (
            anchor,
            Some(SplitPane {
                anchor,
                target: Entity::PLACEHOLDER,
                direction: PaneSplitDirection::from(direction),
                stacks: Vec::new(),
                focus: intent.focus,
                split: topology.is_split(anchor),
                before,
            }),
        )
    } else if intent.automatic {
        let (target, split) = policy.destination(anchor, &intent.url, &topology, &stacks);
        match split.map(|e| SplitPane::try_from((anchor, target, e, false, &topology))) {
            Some(Ok(cmd)) => (target, Some(cmd)),
            Some(Err(())) => (anchor, None),
            None => (target, None),
        }
    } else {
        (anchor, None)
    };
    if let Some(mut cmd) = split_cmd {
        cmd.stacks = stacks
            .stacks(pane, &topology)
            .into_iter()
            .filter(|existing| *existing != stack)
            .collect();
        cmd.focus = intent.focus;
        cmd.before = before;
        cmd.target = commands.spawn_empty().id();
        pane = cmd.target;
        commands.queue(cmd);
    }
    commands
        .entity(stack)
        .insert(ChildOf(pane))
        .remove::<Unplaced>();
    commands.queue(TouchPane(pane));
    if intent.focus {
        commands.entity(stack).insert(LastActivatedAt::now());
        commands.entity(pane).insert(LastActivatedAt::now());
        if let Some(tab) = topology.tab(pane).or_else(|| topology.tab(anchor)) {
            commands.entity(tab).insert(LastActivatedAt::now());
        }
    }
    commands.entity(operation).remove::<Pending>();
    commands.trigger(StackPlaced {
        operation,
        stack,
        result: Ok(pane),
    });
}

fn retire(
    routed: Populated<
        (
            Entity,
            &EntityTarget<Stack>,
            &OpenIntent,
            &PreviousNavigation,
        ),
        With<Routed>,
    >,
    stacks: Query<Option<&vmux_contract::PageNavigation>, With<Stack>>,
    tasks: Query<&vmux_contract::PageOpenTask>,
    mut commands: Commands,
) {
    for (operation, target, intent, previous) in &routed {
        let stack = EntityTargetOps(*target).entity();
        let accepted = stacks
            .get(stack)
            .is_ok_and(|navigation| navigation.map(|navigation| navigation.0) != previous.0)
            || tasks
                .iter()
                .any(|task| task.stack == stack && task.url == intent.url);
        if accepted || stacks.get(stack).is_err() {
            commands.entity(operation).despawn();
        }
    }
}
