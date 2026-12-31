use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_math::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_contract::{PageNavigation, PageOpenTask};
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_ecs::{
    EntityTarget, EntityTargetOps, LastActivatedAt, LayoutProjectionSet, LayoutSet, Order,
};
use vmux_flex::LogicalComputedNode;

use crate::host::command::LayoutRequestSet;
use crate::pane::PaneSplitDirection;
use crate::presentation::PresentationSettleSet;
use crate::stack::Stack;

use super::fit::{FinishOpen, MIN_AUTO_SPLIT_WIDTH, RouteOpen, SplitPane, TouchPane};
use super::query::{
    PlannedTarget, ResolveDestination, ResolveDirection, ResolveLeaves, ResolveReuse,
    ResolvedSplit, ReusedStack, TopologyNode, ValidatePlacement, Validated,
};
use super::{
    CreatedStack, OpenIntent, Pending, PlacementAdmissionSet, PlacementCommitSet,
    PlacementStarting, PreviousNavigation, Routed, StackIntent, StackPlaced, Unplaced,
};

pub(super) struct PlacementCommitPlugin;

impl Plugin for PlacementCommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(fit_split)
            .add_observer(open_reused)
            .add_observer(open_new)
            .add_observer(place)
            .configure_sets(
                Update,
                PlacementCommitSet.in_set(LayoutSet::PlacementCommit),
            )
            .configure_sets(
                PostUpdate,
                PlacementCommitSet.in_set(LayoutSet::PlacementCommit),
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
                    .before(PresentationSettleSet)
                    .before(LayoutProjectionSet::Source),
            )
            .add_systems(PostUpdate, retire.after(PlacementCommitSet));
    }
}

#[derive(EntityEvent)]
struct FitSplit {
    #[event_target]
    operation: Entity,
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
            world.trigger(ValidatePlacement { operation });
            world.flush();
            if world.get::<Validated>(operation).is_some() {
                world.trigger(ResolveReuse { operation });
                world.flush();
                world.trigger(ResolveLeaves { operation });
                world.flush();
                world.trigger(ResolveDirection { operation });
                world.flush();
                world.trigger(ResolveDestination { operation });
                world.flush();
                world.trigger(FitSplit { operation });
                world.flush();
                world.trigger(CommitOpen { operation });
                world.flush();
            }
        } else if world.get::<StackIntent>(operation).is_some() {
            world.trigger(ValidatePlacement { operation });
            world.flush();
            if world.get::<Validated>(operation).is_some() {
                world.trigger(ResolveLeaves { operation });
                world.flush();
                world.trigger(ResolveDirection { operation });
                world.flush();
                world.trigger(ResolveDestination { operation });
                world.flush();
                world.trigger(FitSplit { operation });
                world.flush();
                world.trigger(CommitStack { operation });
                world.flush();
            }
        }
    }
}

fn fit_split(
    event: On<FitSplit>,
    mut operations: Query<(&Validated, &mut PlannedTarget)>,
    nodes: Query<TopologyNode>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, mut planned)) = operations.get_mut(operation) else {
        return;
    };
    let Some(fit) = planned.split else {
        return;
    };
    let direction = fit.explicit.unwrap_or_else(|| {
        let mut current = planned.pane;
        let mut scale = Vec2::ONE;
        let mut size = Vec2::ZERO;
        for _ in 0..128 {
            let Ok(node) = nodes.get(current) else {
                break;
            };
            if let Some(computed) = node.node
                && computed.size != Vec2::ZERO
            {
                size = computed.size * scale;
                break;
            }
            let Some(parent) = node.parent else {
                break;
            };
            let parent = parent.parent();
            if let Ok(parent_node) = nodes.get(parent)
                && let Some(split) = parent_node.split
            {
                let mut total = 0.0;
                for &child in parent_node.children.into_iter().flatten() {
                    if let Ok(cn) = nodes.get(child)
                        && cn.pane
                    {
                        total += cn.weight.map_or(1.0, |s| s.flex_grow);
                    }
                }
                let weight = node.weight.map_or(1.0, |s| s.flex_grow);
                let factor = if total > 0.0 { weight / total } else { 1.0 };
                match split.direction {
                    PaneSplitDirection::Row => scale.x *= factor,
                    PaneSplitDirection::Column => scale.y *= factor,
                }
            }
            current = parent;
        }
        if size.x >= size.y {
            PaneSplitDirection::Row
        } else {
            PaneSplitDirection::Column
        }
    });
    if !fit.horizontal_only || direction == PaneSplitDirection::Row {
        let tab = validated.scope.tab;
        let width = if let Some(tab) = tab
            && let Ok(tn) = nodes.get(tab)
            && let Some(computed) = tn.node
            && LogicalComputedNode::from(computed).0.size.x > 0.0
        {
            LogicalComputedNode::from(computed).0.size.x
        } else {
            let mut root = planned.anchor;
            while let Ok(rn) = nodes.get(root)
                && let Some(parent) = rn.parent
                && nodes.get(parent.parent()).is_ok_and(|p| p.pane)
            {
                root = parent.parent();
            }
            let root_width = nodes
                .get(root)
                .ok()
                .and_then(|n| n.node)
                .map_or(0.0, |n| LogicalComputedNode::from(n).0.size.x);
            if root_width <= 0.0 {
                0.0
            } else {
                let mut siblings = 0.0;
                if let Some(tab) = tab
                    && let Ok(tn) = nodes.get(tab)
                {
                    for &child in tn.children.into_iter().flatten() {
                        if let Ok(cn) = nodes.get(child)
                            && cn.pane
                            && let Some(computed) = cn.node
                        {
                            siblings += LogicalComputedNode::from(computed).0.size.x;
                        }
                    }
                }
                siblings.max(root_width)
            }
        };
        if width > 0.0 && width < MIN_AUTO_SPLIT_WIDTH {
            planned.pane = planned.anchor;
            return;
        }
    }
    commands.entity(operation).insert(ResolvedSplit(direction));
}

fn open_reused(
    event: On<CommitOpen>,
    operations: Query<(&Validated, &OpenIntent, &ReusedStack)>,
    nodes: Query<TopologyNode>,
    tasks: Query<&PageOpenTask>,
    routed: Query<(&EntityTarget<Stack>, &OpenIntent, Has<CreatedStack>), With<Routed>>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, intent, reused)) = operations.get(operation) else {
        return;
    };
    let stack = reused.0;
    let pane = nodes
        .get(stack)
        .ok()
        .and_then(|n| n.parent)
        .map_or(validated.anchor, ChildOf::parent);
    let current = routed
        .iter()
        .find_map(|(t, i, _)| (EntityTargetOps(*t).entity() == stack).then_some(i.url.as_str()))
        .or_else(|| {
            tasks
                .iter()
                .find_map(|t| (t.stack == stack).then_some(t.url.as_str()))
        })
        .or_else(|| {
            nodes
                .get(stack)
                .ok()
                .and_then(|n| n.metadata)
                .map(|p| p.url.as_str())
        });
    let mut focus_tab = None;
    let mut cursor = pane;
    for _ in 0..128 {
        let Ok(node) = nodes.get(cursor) else {
            break;
        };
        if node.tab {
            focus_tab = Some(cursor);
        }
        let Some(parent) = node.parent else {
            break;
        };
        cursor = parent.parent();
    }
    let focus_tab = focus_tab.or(validated.scope.tab);
    if current == Some(intent.url.as_str()) {
        commands.queue(FinishOpen {
            operation,
            request_id: intent.request_id,
            error: None,
            focus: intent.focus.then_some((stack, pane, focus_tab)),
        });
        return;
    }
    let created = routed
        .iter()
        .any(|(t, _, c)| c && EntityTargetOps(*t).entity() == stack);
    let previous_navigation = nodes
        .get(stack)
        .ok()
        .and_then(|n| n.navigation)
        .map(|n| n.0);
    commands.queue(RouteOpen {
        operation,
        stack,
        previous_navigation,
        created,
        new_stack: None,
        focus: intent.focus.then_some((pane, focus_tab)),
        request: Some((intent.url.clone(), intent.request_id)),
    });
}

fn open_new(
    event: On<CommitOpen>,
    operations: Query<
        (
            &Validated,
            &OpenIntent,
            Option<&PlannedTarget>,
            Option<&ResolvedSplit>,
        ),
        Without<ReusedStack>,
    >,
    nodes: Query<TopologyNode>,
    manifests: Query<&PageManifest>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, intent, planned, split)) = operations.get(operation) else {
        return;
    };
    let mut pane = planned.map_or(validated.anchor, |p| p.pane);
    if let Some(split) = split {
        let stacks = nodes
            .get(pane)
            .ok()
            .and_then(|n| n.children)
            .into_iter()
            .flatten()
            .copied()
            .filter(|c| nodes.get(*c).is_ok_and(|n| n.stack && !n.unplaced))
            .collect();
        let target = commands.spawn_empty().id();
        commands.queue(SplitPane {
            anchor: pane,
            target,
            direction: split.0,
            stacks,
            focus: intent.focus,
            split: nodes.get(pane).is_ok_and(|n| n.split.is_some()),
            before: matches!(
                intent.direction,
                Some(PaneDirection::Left | PaneDirection::Top)
            ),
        });
        pane = target;
    } else if PagePlacement::from((manifests.iter(), intent.url.as_str())).refresh {
        commands.queue(TouchPane(pane));
    }
    let stack = commands.spawn_empty().id();
    let mut focus_tab = None;
    let mut cursor = pane;
    for _ in 0..128 {
        let Ok(node) = nodes.get(cursor) else {
            break;
        };
        if node.tab {
            focus_tab = Some(cursor);
        }
        let Some(parent) = node.parent else {
            break;
        };
        cursor = parent.parent();
    }
    let focus_tab = focus_tab.or(validated.scope.tab);
    commands.queue(RouteOpen {
        operation,
        stack,
        previous_navigation: None,
        created: true,
        new_stack: Some((pane, intent.focus)),
        focus: intent.focus.then_some((pane, focus_tab)),
        request: Some((intent.url.clone(), intent.request_id)),
    });
}

fn place(
    event: On<CommitStack>,
    operations: Query<(
        &Validated,
        &EntityTarget<Stack>,
        &StackIntent,
        &PlannedTarget,
        Option<&ResolvedSplit>,
    )>,
    nodes: Query<TopologyNode>,
    mut commands: Commands,
) {
    let operation = event.operation;
    let Ok((validated, target, intent, planned, split)) = operations.get(operation) else {
        return;
    };
    let stack = EntityTargetOps(*target).entity();
    let mut pane = planned.pane;
    if let Some(split) = split {
        let stacks = nodes
            .get(pane)
            .ok()
            .and_then(|n| n.children)
            .into_iter()
            .flatten()
            .copied()
            .filter(|c| *c != stack && nodes.get(*c).is_ok_and(|n| n.stack && !n.unplaced))
            .collect();
        let new_pane = commands.spawn_empty().id();
        commands.queue(SplitPane {
            anchor: pane,
            target: new_pane,
            direction: split.0,
            stacks,
            focus: intent.focus,
            split: nodes.get(pane).is_ok_and(|n| n.split.is_some()),
            before: matches!(
                intent.direction,
                Some(PaneDirection::Left | PaneDirection::Top)
            ),
        });
        pane = new_pane;
    }
    commands
        .entity(stack)
        .insert(ChildOf(pane))
        .remove::<Unplaced>();
    commands.queue(TouchPane(pane));
    if intent.focus {
        commands
            .entity(stack)
            .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        commands
            .entity(pane)
            .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        let mut tab = None;
        let mut current = pane;
        for _ in 0..128 {
            let Ok(node) = nodes.get(current) else {
                break;
            };
            if node.tab {
                tab = Some(current);
            }
            let Some(parent) = node.parent else {
                break;
            };
            current = parent.parent();
        }
        if let Some(tab) = tab.or(validated.scope.tab) {
            commands
                .entity(tab)
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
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
    stacks: Query<Option<&PageNavigation>, With<Stack>>,
    tasks: Query<&PageOpenTask>,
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
