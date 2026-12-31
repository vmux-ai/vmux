use std::collections::BTreeSet;
use std::convert::Infallible;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::store::PageRestore;
use vmux_ecs::page::ArchiveRestoreRequest;

use super::super::topology::{Split, Weight};
use super::{
    Allocated, ApplyWeight, ArchivedPages, Claimed, CleanupSet, ConsumeSet, FocusRestored, InSpace,
    InsertChildAt, OrderedChildren, Promotion, RefuseRestore, RestoreBinding, RestoreIntent,
    ScaffoldOwner, TransferSet, Transferred, ValidateRestore, ValidateTopology,
};

pub(super) struct CommitPlugin;

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, transfer.in_set(TransferSet))
            .add_systems(Update, consume.in_set(ConsumeSet))
            .add_systems(Update, cleanup.in_set(CleanupSet));
    }
}

fn transfer(world: &mut World, allocated: &mut QueryState<Entity, With<Allocated>>) {
    let operations = allocated.iter(world).collect::<Vec<_>>();
    for operation in operations {
        let Some(intent) = world.get::<RestoreIntent>(operation).copied() else {
            continue;
        };
        let validation = ValidateRestore { intent, operation }
            .apply(world)
            .and_then(|()| ValidateTopology(intent.root).apply(world))
            .and_then(|()| BindingValidation { intent, operation }.apply(world));
        if let Err(error) = validation {
            RefuseRestore { operation, error }.apply(world);
            continue;
        }
        PromotionCommit { operation }.apply(world);
        let Ok(pages) = ArchivedPages(intent.root).apply(world);
        for archive in pages {
            let Some(binding) = world.get::<RestoreBinding>(archive) else {
                continue;
            };
            let stack = binding.live;
            world.trigger(ArchiveRestoreRequest { archive, stack });
            world.entity_mut(archive).insert(Transferred);
        }
        world.flush();
        world
            .entity_mut(operation)
            .remove::<Allocated>()
            .insert(Transferred);
    }
}

struct BindingValidation {
    intent: RestoreIntent,
    operation: Entity,
}

impl Command for BindingValidation {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Result<(), String> {
        let Self { intent, operation } = self;
        let Ok(pages) = ArchivedPages(intent.root).apply(world);
        if pages.is_empty() {
            return Err("archive has no pages".into());
        }
        let mut targets = BTreeSet::new();
        for page in pages {
            let Some(binding) = world.get::<RestoreBinding>(page) else {
                return Err("archive page mapping is missing".into());
            };
            let binding_operation = binding.operation;
            let live = binding.live;
            let Ok(in_space) = InSpace(live, intent.space).apply(world);
            if binding_operation != operation
                || !targets.insert(live)
                || world.get::<crate::stack::Stack>(live).is_none()
                || !in_space
                || world
                    .get::<ScaffoldOwner>(live)
                    .is_none_or(|owner| owner.0 != operation)
                || world
                    .get::<Children>(live)
                    .is_some_and(|children| !children.is_empty())
                || world.get::<vmux_contract::PageNavigation>(live).is_some()
            {
                return Err("archive page mapping changed owner or scope".into());
            }
        }
        Ok(())
    }
}

struct PromotionCommit {
    operation: Entity,
}

impl Command for PromotionCommit {
    type Out = ();

    fn apply(self, world: &mut World) {
        let operation = self.operation;
        let mut promotions = world.query::<(Entity, &Promotion, &Split)>();
        let pending = promotions
            .iter(world)
            .filter_map(|(archive, promotion, split)| {
                (promotion.operation == operation).then_some((archive, promotion.live, split.0))
            })
            .collect::<Vec<_>>();
        for (archive, live, direction) in pending {
            let Ok(survivor) = (SurvivorPromotion { live, operation }).apply(world);
            let Ok(children) = OrderedChildren(archive).apply(world);
            let target_order = children
                .iter()
                .find_map(|child| {
                    world
                        .get::<RestoreBinding>(*child)
                        .filter(|binding| binding.operation == operation)
                        .and_then(|_| world.get::<vmux_ecs::Order>(*child))
                        .map(|order| order.0)
                })
                .unwrap_or(1);
            let slot = children.into_iter().find(|child| {
                world
                    .get::<vmux_ecs::Order>(*child)
                    .is_some_and(|order| order.0 != target_order)
            });
            let weight = slot
                .and_then(|slot| world.get::<Weight>(slot))
                .map_or(1.0, |weight| weight.0);
            ApplyWeight(survivor, weight).apply(world);
            InsertChildAt::<crate::pane::Pane>(
                live,
                survivor,
                if target_order == 0 { 1 } else { 0 },
                PhantomData,
            )
            .apply(world);
            let live_weight = world
                .get::<crate::pane::PaneSize>(live)
                .map_or(1.0, |size| size.flex_grow);
            world
                .entity_mut(live)
                .insert(crate::pane::PaneSplitBundle::from(direction));
            ApplyWeight(live, live_weight).apply(world);
            world.entity_mut(archive).remove::<Promotion>();
        }
    }
}

struct SurvivorPromotion {
    live: Entity,
    operation: Entity,
}

impl Command for SurvivorPromotion {
    type Out = Result<Entity, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self { live, operation } = self;
        if let Some(direction) = world
            .get::<crate::pane::PaneSplit>(live)
            .map(|split| split.direction)
        {
            let panes = world
                .get::<Children>(live)
                .map(|children| {
                    children
                        .iter()
                        .filter(|child| {
                            world.get::<crate::pane::Pane>(*child).is_some()
                                && world
                                    .get::<ScaffoldOwner>(*child)
                                    .is_none_or(|owner| owner.0 != operation)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let survivor = world
                .spawn((
                    crate::pane::PaneSplitBundle::from(direction),
                    ChildOf(live),
                    vmux_ecs::LastActivatedAt(0),
                ))
                .id();
            for pane in panes {
                world.entity_mut(pane).insert(ChildOf(survivor));
            }
            return Ok(survivor);
        }
        let stacks = world
            .get::<Children>(live)
            .map(|children| {
                children
                    .iter()
                    .filter(|child| world.get::<crate::stack::Stack>(*child).is_some())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let survivor = world
            .spawn((
                crate::pane::PaneBundle::default(),
                ChildOf(live),
                vmux_ecs::LastActivatedAt(0),
            ))
            .id();
        for stack in stacks {
            world.entity_mut(stack).insert(ChildOf(survivor));
        }
        Ok(survivor)
    }
}

fn consume(
    world: &mut World,
    pages: &mut QueryState<
        (Entity, &RestoreBinding),
        (With<vmux_contract::ArchivedPage>, With<Transferred>),
    >,
) {
    let pending = pages
        .iter(world)
        .map(|(archive, binding)| (archive, binding.operation, binding.live))
        .collect::<Vec<_>>();
    for (archive, operation, stack) in pending {
        if world.get::<Transferred>(operation).is_none() || world.get_entity(stack).is_err() {
            continue;
        }
        let Some(page) = world.get::<vmux_contract::ArchivedPage>(archive).cloned() else {
            continue;
        };
        world
            .entity_mut(stack)
            .remove::<ScaffoldOwner>()
            .insert(PageRestore);
        if world.get::<vmux_ecs::Active>(archive).is_some() {
            FocusRestored(stack).apply(world);
        }
        if let Some(launch) = page.launch {
            world.entity_mut(stack).insert(launch);
        }
        if let Some(workspace) = world.get::<vmux_contract::WorkspaceKind>(archive).copied() {
            world.entity_mut(stack).insert(workspace);
        }
        if !page.url.is_empty() {
            world.write_message(vmux_ecs::PageOpenRequest {
                target: vmux_ecs::PageOpenTarget::Stack(stack),
                url: page.url,
                request_id: None,
            });
        }
        world.despawn(archive);
        let mut owned = world.query::<(Entity, &ScaffoldOwner)>();
        let owners = owned
            .iter(world)
            .filter_map(|(node, owner)| (owner.0 == operation).then_some(node))
            .collect::<Vec<_>>();
        for node in owners {
            world.entity_mut(node).remove::<ScaffoldOwner>();
        }
    }
    let mut done = world.query_filtered::<(Entity, &RestoreIntent), With<Transferred>>();
    let done = done
        .iter(world)
        .map(|(operation, intent)| (operation, intent.root))
        .collect::<Vec<_>>();
    for (operation, root) in done {
        let Some(intent) = world.get::<RestoreIntent>(operation).copied() else {
            continue;
        };
        let Ok(remaining) = ArchivedPages(intent.root).apply(world);
        if !remaining.is_empty() {
            RefuseRestore {
                operation,
                error: "archive transfer target retired".into(),
            }
            .apply(world);
            world.entity_mut(operation).remove::<Transferred>();
            continue;
        }
        world.despawn(root);
        world.despawn(operation);
    }
}

fn cleanup(
    world: &mut World,
    operations: &mut QueryState<(Entity, &RestoreIntent, &vmux_ecs::OperationState)>,
) {
    let retired = operations
        .iter(world)
        .filter_map(|(operation, intent, state)| {
            (!matches!(
                state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            ))
            .then_some((operation, *intent))
        })
        .collect::<Vec<_>>();
    for (operation, intent) in retired {
        let mut owned = world.query::<(Entity, &ScaffoldOwner)>();
        let owners = owned
            .iter(world)
            .filter_map(|(node, owner)| (owner.0 == operation).then_some(node))
            .collect::<Vec<_>>();
        for node in owners.into_iter().rev() {
            if world.get_entity(node).is_err() {
                continue;
            }
            let Ok(empty) = (EmptyScaffoldCheck { operation, node }).apply(world);
            if empty {
                world.despawn(node);
            } else {
                world.entity_mut(node).remove::<ScaffoldOwner>();
            }
        }
        let mut bindings = world.query::<(Entity, &RestoreBinding)>();
        let bound = bindings
            .iter(world)
            .filter_map(|(node, binding)| (binding.operation == operation).then_some(node))
            .collect::<Vec<_>>();
        for node in bound {
            world
                .entity_mut(node)
                .remove::<(RestoreBinding, Promotion)>();
        }
        if world
            .get::<Claimed>(intent.root)
            .is_some_and(|claim| claim.0 == operation)
        {
            world.entity_mut(intent.root).remove::<Claimed>();
        }
        world.despawn(operation);
    }
}

struct EmptyScaffoldCheck {
    operation: Entity,
    node: Entity,
}

impl Command for EmptyScaffoldCheck {
    type Out = Result<bool, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut nodes = vec![self.node];
        while let Some(node) = nodes.pop() {
            if world.get::<vmux_contract::PageNavigation>(node).is_some() {
                return Ok(false);
            }
            if world
                .get::<ScaffoldOwner>(node)
                .is_none_or(|owner| owner.0 != self.operation)
            {
                return Ok(false);
            }
            if let Some(children) = world.get::<Children>(node) {
                nodes.extend(children.iter());
            }
        }
        Ok(true)
    }
}
