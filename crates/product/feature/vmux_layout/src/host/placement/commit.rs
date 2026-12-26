use bevy::ecs::system::Commands;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{EntityTarget, OperationState, Order, PageOpenRequest, PageOpenTarget};

use crate::pane::{Pane, PaneSplitDirection, PaneTree, SpawnCounter, SpawnSeq};
use crate::stack::Stack;

use super::fit::SplitFit;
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
                    .in_set(crate::host::command::LayoutRequestSet::Handle)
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

#[derive(SystemParam)]
struct Writer<'w, 's> {
    tree: PaneTree<'w, 's>,
    commands: Commands<'w, 's>,
    counter: Single<'w, 's, &'static mut SpawnCounter>,
    sequences: Query<'w, 's, &'static SpawnSeq>,
    requests: MessageWriter<'w, PageOpenRequest>,
    responses: MessageWriter<'w, vmux_ecs::agent::AgentCommandResponse>,
}

impl Writer<'_, '_> {
    fn touch(&mut self, pane: Entity) {
        for sequence in &self.sequences {
            self.counter.0 = self.counter.0.max(sequence.0);
        }
        self.counter.0 += 1;
        self.tree.set_spawn_sequence(pane, SpawnSeq(self.counter.0));
    }

    fn split(
        &mut self,
        anchor: Entity,
        direction: PaneSplitDirection,
        stacks: &[Entity],
        focus: bool,
        split: bool,
        before: bool,
    ) -> Entity {
        if split {
            let target = self
                .tree
                .split_or_extend(anchor, direction, stacks, focus, true, before);
            self.touch(target);
            return target;
        }
        let (holder, target) = self
            .tree
            .spawn_split(anchor, direction, stacks, focus, before);
        self.touch(holder);
        self.touch(target);
        target
    }

    fn focus(&mut self, stack: Entity, pane: Entity, tab: Option<Entity>) {
        self.commands.entity(stack).insert(LastActivatedAt::now());
        self.commands.entity(pane).insert(LastActivatedAt::now());
        if let Some(tab) = tab {
            self.commands.entity(tab).insert(LastActivatedAt::now());
        }
    }

    fn open(&mut self, stack: Entity, intent: &OpenIntent) {
        self.requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url: intent.url.clone(),
            request_id: intent.request_id,
        });
    }

    fn complete_reused(&mut self, operation: Entity, intent: &OpenIntent) {
        if let Some(request_id) = intent.request_id {
            self.responses.write(
                vmux_ecs::agent::AgentReply::new(vmux_api::protocol::AgentRequestId(request_id))
                    .ok(),
            );
        }
        self.commands.entity(operation).despawn();
    }

    fn mark_routed(
        &mut self,
        operation: Entity,
        stack: Entity,
        navigation: Option<vmux_ecs::PageOpenId>,
        created: bool,
    ) {
        self.commands.entity(operation).remove::<Pending>().insert((
            EntityTarget::<Stack>::new(stack),
            PreviousNavigation(navigation),
            Routed,
        ));
        if created {
            self.commands.entity(operation).insert(CreatedStack);
        }
    }

    fn refuse_stale(&mut self, operation: Entity, intent: &OpenIntent) {
        if let Some(request_id) = intent.request_id {
            self.responses.write(
                vmux_ecs::agent::AgentReply::new(vmux_api::protocol::AgentRequestId(request_id))
                    .response(vmux_api::protocol::AgentCommandResult::Error(
                        "placement source changed before commit".into(),
                    )),
            );
        }
        self.commands.entity(operation).despawn();
    }
}

fn open(
    event: On<CommitOpen>,
    operations: Query<(&EntityTarget<Pane>, &Scope, &OpenIntent, &OperationState)>,
    routed: Query<(Entity, &EntityTarget<Stack>), With<Routed>>,
    topology: PlacementTopology,
    stacks: PlacementStacks,
    policy: PlacementPolicy,
    fit: SplitFit,
    mut writer: Writer,
) {
    let operation = event.operation;
    let Ok((origin, scope, intent, state)) = operations.get(operation) else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(vmux_ecs::EntityTargetOps(*origin).entity(), *scope)
    {
        writer.refuse_stale(operation, intent);
        return;
    }
    let anchor = vmux_ecs::EntityTargetOps(*origin).entity();
    let reuse = stacks.reuse(
        anchor,
        &intent.url,
        intent.direction.is_none(),
        &topology,
        &policy,
    );
    let (stack, pane, requested, created) = if let Some(stack) = reuse {
        let pane = topology.parent(stack).unwrap_or(anchor);
        let requested = policy.stack_url(stack, &stacks) != Some(intent.url.as_str());
        if requested {
            writer.open(stack, intent);
        }
        (stack, pane, requested, stacks.fresh(stack))
    } else {
        let (mut pane, split) = if let Some(direction) = intent.direction {
            match topology.sibling(anchor, direction) {
                Some(sibling) => (sibling, None),
                None => fit.constrain(
                    anchor,
                    anchor,
                    Some(PaneSplitDirection::from(direction)),
                    true,
                    &topology,
                ),
            }
        } else {
            let (target, split) = policy.destination(anchor, &intent.url, &topology, &stacks, &fit);
            fit.constrain(anchor, target, split, false, &topology)
        };
        let before = matches!(
            intent.direction,
            Some(
                vmux_api::open_target::PaneDirection::Left
                    | vmux_api::open_target::PaneDirection::Top
            )
        );
        if let Some(direction) = split {
            pane = writer.split(
                pane,
                direction,
                &stacks.stacks(pane, &topology),
                intent.focus,
                topology.is_split(pane),
                before,
            );
        } else if policy.placement(&intent.url).refresh {
            writer.touch(pane);
        }
        let activity = if intent.focus {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let stack = writer
            .commands
            .spawn((Stack::bundle(), activity, ChildOf(pane)))
            .insert(vmux_ecs::PageMetadata {
                url: intent.url.clone(),
                ..Default::default()
            })
            .id();
        writer.open(stack, intent);
        (stack, pane, true, true)
    };
    if intent.focus {
        writer.focus(
            stack,
            pane,
            topology.tab(pane).or_else(|| topology.tab(anchor)),
        );
    }
    if !requested {
        writer.complete_reused(operation, intent);
        return;
    }
    for (previous, target) in &routed {
        if previous != operation && vmux_ecs::EntityTargetOps(*target).entity() == stack {
            writer.commands.entity(previous).despawn();
        }
    }
    writer.mark_routed(operation, stack, stacks.navigation(stack), created);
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
    fit: SplitFit,
    mut writer: Writer,
) {
    let operation = event.operation;
    let Ok((origin, target, scope, intent, state)) = operations.get(operation) else {
        return;
    };
    let stack = vmux_ecs::EntityTargetOps(*target).entity();
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(vmux_ecs::EntityTargetOps(*origin).entity(), *scope)
        || !stacks.unadmitted(stack, &topology)
    {
        if stacks.stack_exists(stack) && topology.parent(stack).is_some() {
            writer.commands.entity(stack).remove::<Unplaced>();
        }
        writer.commands.entity(operation).remove::<Pending>();
        writer.commands.trigger(StackPlaced {
            operation,
            stack,
            result: Err("placement source changed before commit".into()),
        });
        return;
    }
    let anchor = if intent.primary_anchor {
        policy.primary(
            vmux_ecs::EntityTargetOps(*origin).entity(),
            &topology,
            &stacks,
        )
    } else {
        vmux_ecs::EntityTargetOps(*origin).entity()
    };
    let (mut pane, split) = if let Some(direction) = intent.direction {
        (anchor, Some(PaneSplitDirection::from(direction)))
    } else if intent.automatic {
        let (target, split) = policy.destination(anchor, &intent.url, &topology, &stacks, &fit);
        fit.constrain(anchor, target, split, false, &topology)
    } else {
        (anchor, None)
    };
    let before = matches!(
        intent.direction,
        Some(
            vmux_api::open_target::PaneDirection::Left | vmux_api::open_target::PaneDirection::Top
        )
    );
    if let Some(direction) = split {
        let existing: Vec<_> = stacks
            .stacks(pane, &topology)
            .into_iter()
            .filter(|existing| *existing != stack)
            .collect();
        pane = writer.split(
            pane,
            direction,
            &existing,
            intent.focus,
            topology.is_split(pane),
            before,
        );
    }
    writer
        .commands
        .entity(stack)
        .insert(ChildOf(pane))
        .remove::<Unplaced>();
    writer.touch(pane);
    if intent.focus {
        writer.focus(
            stack,
            pane,
            topology.tab(pane).or_else(|| topology.tab(anchor)),
        );
    }
    writer.commands.entity(operation).remove::<Pending>();
    writer.commands.trigger(StackPlaced {
        operation,
        stack,
        result: Ok(pane),
    });
}

fn retire(
    routed: Query<
        (
            Entity,
            &EntityTarget<Stack>,
            &OpenIntent,
            &PreviousNavigation,
        ),
        With<Routed>,
    >,
    stacks: Query<Option<&vmux_ecs::PageNavigation>, With<Stack>>,
    tasks: Query<&vmux_ecs::PageOpenTask>,
    mut commands: Commands,
) {
    for (operation, target, intent, previous) in &routed {
        let stack = vmux_ecs::EntityTargetOps(*target).entity();
        let accepted = stacks.get(stack).is_ok_and(|navigation| {
            navigation.map(|navigation| vmux_ecs::PageNavigationOps(*navigation).id()) != previous.0
        }) || tasks
            .iter()
            .any(|task| task.stack == stack && task.url == intent.url);
        if accepted || stacks.get(stack).is_err() {
            commands.entity(operation).despawn();
        }
    }
}
