use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_ecs::system::SystemParam;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_contract::agent::{AgentCommandResponse, AgentReply};
use vmux_ecs::{
    EntityTarget, EntityTargetOps, LastActivatedAt, OperationState, Order, PageMetadata,
    PageOpenRequest, PageOpenTarget,
};

use crate::host::command::LayoutRequestSet;
use crate::pane::{
    Pane, PaneBundle, PaneSplitBundle, PaneSplitDirection, SpawnCounter, SpawnSeq, SplitEntrance,
};
use crate::stack::{Stack, StackBundle};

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

#[derive(SystemParam)]
struct Writer<'w, 's> {
    commands: Commands<'w, 's>,
    counter: Single<'w, 's, &'static mut SpawnCounter>,
    sequences: Query<'w, 's, &'static SpawnSeq>,
    requests: MessageWriter<'w, PageOpenRequest>,
    responses: MessageWriter<'w, AgentCommandResponse>,
}

impl Writer<'_, '_> {
    fn touch(&mut self, pane: Entity) {
        for sequence in &self.sequences {
            self.counter.0 = self.counter.0.max(sequence.0);
        }
        self.counter.0 += 1;
        self.commands.entity(pane).insert(SpawnSeq(self.counter.0));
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
        let entrance = SplitEntrance { direction, before };
        if split {
            let activity = focus
                .then(LastActivatedAt::now)
                .unwrap_or(LastActivatedAt(0));
            let target = if before {
                let pane = self
                    .commands
                    .spawn((PaneBundle::default(), activity, entrance))
                    .id();
                self.commands.entity(anchor).insert_children(0, &[pane]);
                pane
            } else {
                self.commands
                    .spawn((PaneBundle::default(), activity, entrance, ChildOf(anchor)))
                    .id()
            };
            self.touch(target);
            return target;
        }
        let now = LastActivatedAt::now().0;
        let (existing_activity, new_activity) = if focus {
            (LastActivatedAt(now.saturating_sub(1)), LastActivatedAt(now))
        } else {
            (LastActivatedAt(now), LastActivatedAt(0))
        };
        let new_bundle = (
            PaneBundle::default(),
            new_activity,
            entrance,
            ChildOf(anchor),
        );
        let existing_bundle = (PaneBundle::default(), existing_activity, ChildOf(anchor));
        let (holder, target) = if before {
            let new = self.commands.spawn(new_bundle).id();
            (self.commands.spawn(existing_bundle).id(), new)
        } else {
            let existing = self.commands.spawn(existing_bundle).id();
            (existing, self.commands.spawn(new_bundle).id())
        };
        for tab in stacks {
            self.commands.entity(*tab).insert(ChildOf(holder));
        }
        self.commands
            .entity(anchor)
            .insert(PaneSplitBundle::from(direction));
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

    fn finish_open(
        &mut self,
        operation: Entity,
        request_id: Option<[u8; 16]>,
        error: Option<&str>,
    ) {
        if let Some(id) = request_id {
            let reply = AgentReply::new(AgentRequestId(id));
            self.responses.write(match error {
                Some(msg) => reply.response(AgentCommandResult::Error(msg.into())),
                None => reply.ok(),
            });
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
    let anchor = EntityTargetOps(*origin).entity();
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(anchor, *scope)
    {
        let err = "placement source changed before commit";
        writer.finish_open(operation, intent.request_id, Some(err));
        return;
    }
    let auto = intent.direction.is_none();
    let reuse = stacks.reuse(anchor, &intent.url, auto, &topology, &policy);
    let (stack, pane, requested, created) = if let Some(stack) = reuse {
        let pane = topology.parent(stack).unwrap_or(anchor);
        let requested = policy.stack_url(stack, &stacks) != Some(intent.url.as_str());
        if requested {
            writer.open(stack, intent);
        }
        (stack, pane, requested, stacks.fresh(stack))
    } else {
        let (mut pane, split) = match intent.direction {
            Some(dir) => match topology.sibling(anchor, dir) {
                Some(sibling) => (sibling, None),
                None => fit.constrain(anchor, anchor, Some(dir.into()), true, &topology),
            },
            None => {
                let (dst, s) = policy.destination(anchor, &intent.url, &topology, &stacks, &fit);
                fit.constrain(anchor, dst, s, false, &topology)
            }
        };
        if let Some(dir) = split {
            let before = matches!(
                intent.direction,
                Some(PaneDirection::Left | PaneDirection::Top)
            );
            let existing = stacks.stacks(pane, &topology);
            let is_split = topology.is_split(pane);
            pane = writer.split(pane, dir, &existing, intent.focus, is_split, before);
        } else if policy.placement(&intent.url).refresh {
            writer.touch(pane);
        }
        let activity = if intent.focus {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let meta = PageMetadata {
            url: intent.url.clone(),
            ..Default::default()
        };
        let bundle = (StackBundle::default(), activity, ChildOf(pane));
        let stack = writer.commands.spawn(bundle).insert(meta).id();
        writer.open(stack, intent);
        (stack, pane, true, true)
    };
    if intent.focus {
        let tab = topology.tab(pane).or_else(|| topology.tab(anchor));
        writer.focus(stack, pane, tab);
    }
    if !requested {
        writer.finish_open(operation, intent.request_id, None);
        return;
    }
    for (previous, target) in &routed {
        if previous != operation && EntityTargetOps(*target).entity() == stack {
            writer.commands.entity(previous).despawn();
        }
    }
    let mut cmd = writer.commands.entity(operation);
    cmd.remove::<Pending>().insert((
        EntityTarget::<Stack>::new(stack),
        PreviousNavigation(stacks.navigation(stack)),
        Routed,
    ));
    if created {
        cmd.insert(CreatedStack);
    }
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
    let stack = EntityTargetOps(*target).entity();
    if !matches!(state, OperationState::Pending | OperationState::Running)
        || !topology.valid(EntityTargetOps(*origin).entity(), *scope)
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
        policy.primary(EntityTargetOps(*origin).entity(), &topology, &stacks)
    } else {
        EntityTargetOps(*origin).entity()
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
        Some(PaneDirection::Left | PaneDirection::Top)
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
