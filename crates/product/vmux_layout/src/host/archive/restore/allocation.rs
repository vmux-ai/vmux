use std::collections::BTreeSet;
use std::convert::Infallible;
use std::marker::PhantomData;
use vmux_cef::prelude::HostWindow;

use bevy_ecs::prelude::*;

use super::super::topology::{Id, InvalidTopology, Leaf, Origin, Slot, Split, Weight};
use super::{
    AllocatePages, ApplyWeight, FirstLeaf, InSpace, InsertChildAt, OrderedChildren, Promotion,
    RestoreBinding, RestoreIntent, ScaffoldOwner,
};

pub(super) struct GroupAllocation {
    pub(super) intent: RestoreIntent,
    pub(super) operation: Entity,
    pub(super) directory: Option<String>,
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
                crate::tab::TabBundle::default(),
                vmux_ecs::LastActivatedAt(vmux_ecs::UnixMillis::now().0),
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
            InsertChildAt::<crate::tab::Tab>(intent.space, tab, index, PhantomData).apply(world);
        }
        let mut pending = vec![(intent.root, tab)];
        while let Some((archive_parent, live_parent)) = pending.pop() {
            let Ok(children) = OrderedChildren(archive_parent).apply(world);
            for archive in children {
                if world.get::<vmux_contract::ArchivedPage>(archive).is_some() {
                    continue;
                }
                let id = world
                    .get::<Id>(archive)
                    .map(|id| id.0.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let live = if let Some(direction) = world.get::<Split>(archive).map(|split| split.0)
                {
                    world
                        .spawn((
                            crate::pane::PaneSplitBundle::from(direction),
                            ChildOf(live_parent),
                            ScaffoldOwner(operation),
                        ))
                        .id()
                } else {
                    world
                        .spawn((
                            crate::pane::PaneBundle::default(),
                            ChildOf(live_parent),
                            ScaffoldOwner(operation),
                        ))
                        .id()
                };
                let weight = world.get::<Weight>(archive).map_or(1.0, |weight| weight.0);
                world
                    .entity_mut(live)
                    .insert((crate::pane::PaneId(id), vmux_ecs::LastActivatedAt(0)));
                ApplyWeight(live, weight).apply(world);
                if archive_parent == intent.root {
                    world.entity_mut(live).insert((
                        HostWindow(intent.window),
                        crate::window::WindowHost(intent.window),
                    ));
                }
                world
                    .entity_mut(archive)
                    .insert(RestoreBinding { operation, live });
                if world.get::<Leaf>(archive).is_some() || world.get::<Slot>(archive).is_some() {
                    AllocatePages {
                        operation,
                        leaf: archive,
                        live,
                    }
                    .apply(world);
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

pub(super) struct SingleAllocation {
    pub(super) intent: RestoreIntent,
    pub(super) operation: Entity,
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
                    .find(|&leaf| {
                        let Ok(in_space) = InSpace(leaf, intent.space).apply(world);
                        in_space
                    })
                    .and_then(|leaf| {
                        let Ok(first) = FirstLeaf(leaf).apply(world);
                        first
                    })
                    .or_else(|| {
                        let Ok(reattached) = (ReattachAllocation {
                            intent,
                            operation,
                            leaf: node,
                        })
                        .apply(world);
                        reattached
                    });
                let live = match live {
                    Some(live) => live,
                    None => {
                        let tab = world
                            .spawn((
                                crate::tab::TabBundle::default(),
                                ChildOf(intent.space),
                                vmux_ecs::LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                                ScaffoldOwner(operation),
                            ))
                            .id();
                        if intent.origin_matches
                            && let Some(index) = world
                                .get::<Origin>(intent.root)
                                .and_then(|origin| origin.tab_index)
                        {
                            InsertChildAt::<crate::tab::Tab>(intent.space, tab, index, PhantomData)
                                .apply(world);
                        }
                        world
                            .spawn((
                                crate::pane::PaneBundle::default(),
                                ChildOf(tab),
                                HostWindow(intent.window),
                                crate::window::WindowHost(intent.window),
                                ScaffoldOwner(operation),
                            ))
                            .id()
                    }
                };
                world
                    .entity_mut(node)
                    .insert(RestoreBinding { operation, live });
                AllocatePages {
                    operation,
                    leaf: node,
                    live,
                }
                .apply(world);
                break;
            }
            let Ok(children) = OrderedChildren(node).apply(world);
            nodes.extend(children);
        }
    }
}

struct ReattachAllocation {
    intent: RestoreIntent,
    operation: Entity,
    leaf: Entity,
}

impl Command for ReattachAllocation {
    type Out = Result<Option<Entity>, Infallible>;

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
            .find(|&pane| {
                let Ok(in_space) = InSpace(pane, intent.space).apply(world);
                in_space
            })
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
                let Ok(needs_promotion) = (PromotionCheck {
                    parent,
                    live,
                    operation,
                })
                .apply(world);
                if needs_promotion {
                    world
                        .entity_mut(parent)
                        .insert(Promotion { operation, live });
                }
                let weight = world.get::<Weight>(archive).map_or(1.0, |weight| weight.0);
                let child = match world.get::<Split>(archive).map(|split| split.0) {
                    Some(direction) => world.spawn((
                        crate::pane::PaneSplitBundle::from(direction),
                        crate::pane::PaneId(id),
                        ChildOf(live),
                        ScaffoldOwner(operation),
                    )),
                    None => world.spawn((
                        crate::pane::PaneBundle::default(),
                        crate::pane::PaneId(id),
                        ChildOf(live),
                        ScaffoldOwner(operation),
                    )),
                }
                .id();
                ApplyWeight(child, weight).apply(world);
                let index = world
                    .get::<vmux_ecs::Order>(archive)
                    .map_or(usize::MAX, |order| order.0 as usize);
                InsertChildAt::<crate::pane::Pane>(live, child, index, PhantomData).apply(world);
                live = child;
            }
            world
                .entity_mut(archive)
                .insert(RestoreBinding { operation, live });
        }
        FirstLeaf(live).apply(world)
    }
}

struct PromotionCheck {
    parent: Entity,
    live: Entity,
    operation: Entity,
}

impl Command for PromotionCheck {
    type Out = Result<bool, Infallible>;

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
        if live_split.direction != archived_split.0 {
            return Ok(true);
        }
        let Ok(archived_children) = OrderedChildren(parent).apply(world);
        if archived_children.len() != 2 {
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

pub(super) struct ValidateTopology(pub(super) Entity);

impl Command for ValidateTopology {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Result<(), String> {
        let root = self.0;
        let mut topology = world.query::<(
            Option<&Id>,
            Option<&Weight>,
            Has<Split>,
            Has<Leaf>,
            Has<Slot>,
        )>();
        let mut nodes = vec![root];
        let mut visited = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut pages = 0;
        while let Some(node) = nodes.pop() {
            let Ok((id, weight, split, leaf, slot)) = topology.get(world, node) else {
                return Err("archive node is missing".into());
            };
            if !visited.insert(node) || world.get::<InvalidTopology>(node).is_some() {
                return Err("archive topology is invalid or cyclic".into());
            }
            if let Some(weight) = weight
                && (!weight.0.is_finite() || weight.0 <= 0.0)
            {
                return Err("archive node weight is invalid".into());
            }
            if node != root && !slot && world.get::<vmux_contract::ArchivedPage>(node).is_none() {
                let Some(id) = id else {
                    return Err("archive node identity is missing".into());
                };
                if id.0.is_empty() || !ids.insert(id.0.as_str()) {
                    return Err("archive node identity conflicts".into());
                }
                if split == leaf {
                    return Err("archive node kind is invalid".into());
                }
            }
            if world.get::<vmux_contract::ArchivedPage>(node).is_some() {
                pages += 1;
                if world
                    .get::<ChildOf>(node)
                    .is_none_or(|parent| world.get::<Leaf>(parent.parent()).is_none())
                {
                    return Err("archive page has no leaf owner".into());
                }
            }
            let mut orders = BTreeSet::new();
            if let Some(children) = world.get::<Children>(node) {
                for child in children.iter() {
                    if world.get::<vmux_contract::ArchivedPage>(node).is_some() {
                        continue;
                    }
                    let Some(order) = world.get::<vmux_ecs::Order>(child) else {
                        return Err("archive node order is missing".into());
                    };
                    if !orders.insert(order.0) {
                        return Err("archive sibling order conflicts".into());
                    }
                    nodes.push(child);
                }
            }
        }
        if pages == 0 {
            return Err("archive has no pages".into());
        }
        Ok(())
    }
}
