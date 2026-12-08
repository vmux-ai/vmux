use bevy::prelude::*;

use super::super::topology::{
    Id, Leaf, Origin, Slot, Split, SplitOps, TabDirectory, TabGroup, Weight,
};
use super::{
    AllocateSet, Allocated, Prepared, Promotion, RestoreBinding, RestoreIntent, ScaffoldOwner,
    Topology,
};

pub(super) struct AllocationPlugin;

impl Plugin for AllocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, allocate.in_set(AllocateSet));
    }
}

fn allocate(world: &mut World, prepared: &mut QueryState<Entity, With<Prepared>>) {
    let mut nodes = world.query::<(
        Option<&Id>,
        Option<&Weight>,
        Has<Split>,
        Has<Leaf>,
        Has<Slot>,
    )>();
    let prepared = prepared.iter(world).collect::<Vec<_>>();
    for operation in prepared {
        let Some(intent) = world.get::<RestoreIntent>(operation).copied() else {
            continue;
        };
        if let Err(error) = Topology::validate(intent, world, operation, &mut nodes) {
            Topology::refuse(world, operation, error);
            continue;
        }
        if world.get::<TabGroup>(intent.root).is_some() {
            let directory = world
                .get::<TabDirectory>(intent.root)
                .and_then(|directory| directory.0.clone());
            GroupAllocation {
                intent,
                operation,
                directory,
            }
            .apply(world);
        } else {
            SingleAllocation { intent, operation }.apply(world);
        }
        world
            .entity_mut(operation)
            .remove::<Prepared>()
            .insert(Allocated);
        world.flush();
    }
}

struct GroupAllocation {
    intent: RestoreIntent,
    operation: Entity,
    directory: Option<String>,
}

impl Command for GroupAllocation {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self {
            intent,
            operation,
            directory,
        } = self;
        let name = world
            .get::<Name>(intent.root)
            .map(|name| name.as_str().to_owned())
            .unwrap_or_default();
        let tab = world
            .spawn((
                crate::tab::Tab::bundle(),
                vmux_ecs::LastActivatedAt::now(),
                ChildOf(intent.space),
                ScaffoldOwner(operation),
            ))
            .id();
        world.entity_mut(tab).insert(crate::tab::Tab {
            name,
            startup_dir: directory,
        });
        if intent.origin_matches
            && let Some(index) = world
                .get::<Origin>(intent.root)
                .and_then(|origin| origin.tab_index)
        {
            Topology::insert_at::<crate::tab::Tab>(world, intent.space, tab, index);
        }
        let mut pending = vec![(intent.root, tab)];
        while let Some((archive_parent, live_parent)) = pending.pop() {
            let children = Topology::ordered_children(world, archive_parent);
            for archive in children {
                if world.get::<vmux_ecs::ArchivedPage>(archive).is_some() {
                    continue;
                }
                let id = world
                    .get::<Id>(archive)
                    .map(|id| id.0.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let live = if let Some(axis) = world
                    .get::<Split>(archive)
                    .map(|split| SplitOps(split).axis())
                {
                    let direction = Topology::direction(axis);
                    world
                        .spawn((
                            crate::pane::Pane::split_bundle(direction),
                            ChildOf(live_parent),
                            ScaffoldOwner(operation),
                        ))
                        .id()
                } else {
                    world
                        .spawn((
                            crate::pane::Pane::bundle(),
                            ChildOf(live_parent),
                            ScaffoldOwner(operation),
                        ))
                        .id()
                };
                let weight = world.get::<Weight>(archive).map_or(1.0, |weight| weight.0);
                world
                    .entity_mut(live)
                    .insert((crate::pane::PaneId(id), vmux_ecs::LastActivatedAt(0)));
                Topology::apply_weight(world, live, weight);
                if archive_parent == intent.root {
                    world
                        .entity_mut(live)
                        .insert(bevy_cef::prelude::HostWindow(intent.window));
                }
                world
                    .entity_mut(archive)
                    .insert(RestoreBinding { operation, live });
                if world.get::<Leaf>(archive).is_some() || world.get::<Slot>(archive).is_some() {
                    Topology::allocate_pages(world, operation, archive, live);
                } else {
                    pending.push((archive, live));
                }
            }
        }
        world.entity_mut(intent.root).insert(RestoreBinding {
            operation,
            live: tab,
        });
    }
}

struct SingleAllocation {
    intent: RestoreIntent,
    operation: Entity,
}

impl Command for SingleAllocation {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self { intent, operation } = self;
        let mut nodes = vec![intent.root];
        while let Some(node) = nodes.pop() {
            if world.get::<Leaf>(node).is_some() {
                let id = world
                    .get::<Id>(node)
                    .map(|id| id.0.clone())
                    .unwrap_or_default();
                let mut leaves = world.query_filtered::<(Entity, &crate::pane::PaneId), (
                    With<crate::pane::Pane>,
                    Without<crate::presentation::Retiring>,
                )>();
                let candidates = leaves
                    .iter(world)
                    .filter_map(|(leaf, value)| (value.0 == id).then_some(leaf))
                    .collect::<Vec<_>>();
                let live = candidates
                    .into_iter()
                    .find(|leaf| Topology::in_space(world, *leaf, intent.space))
                    .and_then(|leaf| Topology::first_leaf(world, leaf))
                    .or_else(|| {
                        ReattachAllocation {
                            intent,
                            operation,
                            leaf: node,
                        }
                        .apply(world)
                        .unwrap()
                    });
                let live = match live {
                    Some(live) => live,
                    None => {
                        let tab = world
                            .spawn((
                                crate::tab::Tab::bundle(),
                                ChildOf(intent.space),
                                vmux_ecs::LastActivatedAt::now(),
                                ScaffoldOwner(operation),
                            ))
                            .id();
                        if intent.origin_matches
                            && let Some(index) = world
                                .get::<Origin>(intent.root)
                                .and_then(|origin| origin.tab_index)
                        {
                            Topology::insert_at::<crate::tab::Tab>(world, intent.space, tab, index);
                        }
                        world
                            .spawn((
                                crate::pane::Pane::bundle(),
                                ChildOf(tab),
                                bevy_cef::prelude::HostWindow(intent.window),
                                ScaffoldOwner(operation),
                            ))
                            .id()
                    }
                };
                world
                    .entity_mut(node)
                    .insert(RestoreBinding { operation, live });
                Topology::allocate_pages(world, operation, node, live);
                break;
            }
            nodes.extend(Topology::ordered_children(world, node));
        }
    }
}

struct ReattachAllocation {
    intent: RestoreIntent,
    operation: Entity,
    leaf: Entity,
}

impl Command for ReattachAllocation {
    type Out = Result<Option<Entity>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self {
            intent,
            operation,
            leaf,
        } = self;
        let mut path = vec![leaf];
        let mut current = leaf;
        while let Some(parent) = world.get::<ChildOf>(current) {
            current = parent.parent();
            if current == intent.root {
                break;
            }
            path.push(current);
        }
        path.reverse();
        let Some((&root, id)) = path
            .first()
            .filter(|&&root| world.get::<Split>(root).is_some())
            .and_then(|root| world.get::<Id>(*root).map(|id| (root, id.0.clone())))
        else {
            return Ok(None);
        };
        let mut panes = world.query_filtered::<(Entity, &crate::pane::PaneId), (
            With<crate::pane::Pane>,
            Without<crate::presentation::Retiring>,
        )>();
        let Some(mut live) = panes
            .iter(world)
            .filter_map(|(pane, value)| (value.0 == id).then_some(pane))
            .collect::<Vec<_>>()
            .into_iter()
            .find(|pane| Topology::in_space(world, *pane, intent.space))
        else {
            return Ok(None);
        };
        world
            .entity_mut(root)
            .insert(RestoreBinding { operation, live });
        for nodes in path.windows(2) {
            let (parent, archive) = (nodes[0], nodes[1]);
            let Some(id) = world.get::<Id>(archive).map(|id| id.0.clone()) else {
                return Ok(None);
            };
            let existing = world.get::<Children>(live).and_then(|children| {
                children.iter().find(|child| {
                    world
                        .get::<crate::pane::PaneId>(*child)
                        .is_some_and(|value| value.0 == id)
                })
            });
            if let Some(existing) = existing {
                live = existing;
            } else {
                if (PromotionCheck {
                    parent,
                    live,
                    operation,
                })
                .apply(world)
                .unwrap()
                {
                    world
                        .entity_mut(parent)
                        .insert(Promotion { operation, live });
                }
                let weight = world.get::<Weight>(archive).map_or(1.0, |weight| weight.0);
                let child = match world
                    .get::<Split>(archive)
                    .map(|split| SplitOps(split).axis())
                {
                    Some(axis) => world.spawn((
                        crate::pane::Pane::split_bundle(Topology::direction(axis)),
                        crate::pane::PaneId(id),
                        ChildOf(live),
                        ScaffoldOwner(operation),
                    )),
                    None => world.spawn((
                        crate::pane::Pane::bundle(),
                        crate::pane::PaneId(id),
                        ChildOf(live),
                        ScaffoldOwner(operation),
                    )),
                }
                .id();
                Topology::apply_weight(world, child, weight);
                let index = world
                    .get::<vmux_ecs::Order>(archive)
                    .map_or(usize::MAX, |order| order.0 as usize);
                Topology::insert_at::<crate::pane::Pane>(world, live, child, index);
                live = child;
            }
            world
                .entity_mut(archive)
                .insert(RestoreBinding { operation, live });
        }
        Ok(Topology::first_leaf(world, live))
    }
}

struct PromotionCheck {
    parent: Entity,
    live: Entity,
    operation: Entity,
}

impl Command for PromotionCheck {
    type Out = Result<bool, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self {
            parent,
            live,
            operation,
        } = self;
        let Some(live_split) = world.get::<crate::pane::PaneSplit>(live) else {
            return Ok(true);
        };
        let Some(archived_split) = world.get::<Split>(parent) else {
            return Ok(false);
        };
        if live_split.direction != Topology::direction(SplitOps(archived_split).axis()) {
            return Ok(true);
        }
        let archived_children = Topology::ordered_children(world, parent).len();
        if archived_children != 2 {
            return Ok(false);
        }
        let existing_panes = world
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
                    .count()
            })
            .unwrap_or(0);
        Ok(existing_panes >= 2)
    }
}
