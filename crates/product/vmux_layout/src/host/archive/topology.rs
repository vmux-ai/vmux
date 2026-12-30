use std::collections::BTreeSet;
use std::convert::Infallible;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::{ArchivedPage, ArchivedPagePosition, ArchivedTabPage, SplitAxis};
use vmux_ecs::{CreatedAt, Order};
use vmux_store::Save;

pub(super) use metadata::{InvalidTopology, Materialized, Origin, TabDirectory, TabGroup};
pub(super) use nodes::{Id, Leaf, Slot, Split, Weight};

use metadata::ValidateMembership;
use nodes::{EnsureSlot, OrderedChildren, ReplaceSlot, ValidateSlotReplacement};

mod metadata;
mod nodes;

pub(super) struct TopologyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TopologySet;

impl Plugin for TopologyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkspaceStoredPlugin::<Root>::default(),
            WorkspaceStoredPlugin::<TabGroup>::default(),
            WorkspaceStoredPlugin::<Origin>::default(),
            WorkspaceStoredPlugin::<TabDirectory>::default(),
            WorkspaceStoredPlugin::<Id>::default(),
            WorkspaceStoredPlugin::<Split>::default(),
            WorkspaceStoredPlugin::<Leaf>::default(),
            WorkspaceStoredPlugin::<Slot>::default(),
            WorkspaceStoredPlugin::<Weight>::default(),
            WorkspaceStoredPlugin::<Materialized>::default(),
            WorkspaceStoredPlugin::<InvalidTopology>::default(),
        ))
        .add_systems(
            Update,
            materialize
                .in_set(TopologySet)
                .after(super::CaptureEarlySet)
                .after(super::CaptureLateSet)
                .before(super::restore::RestoreAdmissionSet),
        );
    }
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(super) struct Root;

type PendingPages = QueryState<
    (
        Entity,
        &'static ArchivedPage,
        Option<&'static ArchivedTabPage>,
        Option<&'static ArchivedPagePosition>,
    ),
    (
        With<ArchivedPage>,
        Without<Materialized>,
        Without<InvalidTopology>,
    ),
>;

fn materialize(world: &mut World, pages: &mut PendingPages) {
    let pending = pages
        .iter(world)
        .map(|(page, metadata, tab, position)| {
            (
                page,
                metadata.clone(),
                tab.cloned(),
                position.cloned().unwrap_or_default(),
            )
        })
        .collect::<Vec<_>>();
    for (page, metadata, tab, position) in pending {
        MaterializePage {
            page,
            metadata,
            tab,
            position,
        }
        .apply(world);
        world.flush();
    }
}

impl Root {
    pub(super) const CAPACITY: usize = 25;
    pub(super) const TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
}

pub(super) struct ValidatedArchivedPosition;

impl TryFrom<&ArchivedPagePosition> for ValidatedArchivedPosition {
    type Error = String;

    fn try_from(position: &ArchivedPagePosition) -> Result<Self, Self::Error> {
        if position.stack_index > u32::MAX as usize {
            return Err("archive stack order exceeds supported range".into());
        }
        if position.pane_path.is_empty() {
            return Ok(Self);
        }
        if position.leaf_pane_id.is_empty() {
            return Err("archive leaf identity is missing".into());
        }
        let mut seen = BTreeSet::new();
        for step in &position.pane_path {
            if step.split_id.is_empty() || !seen.insert(step.split_id.as_str()) {
                return Err("archive split path is cyclic or missing identity".into());
            }
            if step.child_index >= step.flex_weights.len()
                || step
                    .flex_weights
                    .iter()
                    .any(|weight| !weight.is_finite() || *weight <= 0.0)
            {
                return Err("archive split order or weight is invalid".into());
            }
        }
        if seen.contains(position.leaf_pane_id.as_str()) {
            return Err("archive leaf is also a split".into());
        }
        Ok(Self)
    }
}

struct MaterializePage {
    page: Entity,
    metadata: ArchivedPage,
    tab: Option<ArchivedTabPage>,
    position: ArchivedPagePosition,
}

impl Command for MaterializePage {
    type Out = ();

    fn apply(self, world: &mut World) {
        let group_id = self
            .tab
            .as_ref()
            .map(|tab| tab.group_id.as_str())
            .filter(|id| !id.is_empty());
        let mut roots = world.query_filtered::<(Entity, &Id), With<Root>>();
        let existing = group_id.and_then(|group| {
            roots
                .iter(world)
                .find_map(|(root, id)| (id.0 == group).then_some(root))
        });
        let root = match existing {
            Some(root) => root,
            None => {
                let root = world
                    .spawn((
                        Root,
                        Id(group_id
                            .map(str::to_owned)
                            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())),
                        Name::new(
                            self.tab
                                .as_ref()
                                .map(|tab| tab.tab_name.clone())
                                .unwrap_or_else(|| self.metadata.title.clone()),
                        ),
                        CreatedAt(self.metadata.closed_at),
                        Origin {
                            space_id: self.metadata.space_id.clone(),
                            tab_index: self.metadata.tab_index,
                        },
                        Materialized,
                    ))
                    .id();
                if let Some(tab) = &self.tab {
                    world
                        .entity_mut(root)
                        .insert((TabGroup, TabDirectory(tab.tab_startup_dir.clone())));
                }
                root
            }
        };
        let leaf = match ValidatedArchivedPosition::try_from(&self.position)
            .and_then(|_| {
                ValidateMembership {
                    root,
                    page: self.metadata.clone(),
                    tab: self.tab.clone(),
                }
                .apply(world)
            })
            .and_then(|()| {
                ValidateExistingTopology {
                    root,
                    position: self.position.clone(),
                }
                .apply(world)
            })
            .and_then(|()| {
                MaterializePosition {
                    root,
                    position: self.position.clone(),
                }
                .apply(world)
            }) {
            Ok(leaf) => leaf,
            Err(error) => {
                world
                    .entity_mut(root)
                    .insert(InvalidTopology(error.clone()));
                world
                    .entity_mut(self.page)
                    .insert((ChildOf(root), InvalidTopology(error)));
                return;
            }
        };
        let mut target = world.entity_mut(self.page);
        target.insert((
            ChildOf(leaf),
            Order(self.position.stack_index as u32),
            Materialized,
        ));
        if self.tab.as_ref().is_none_or(|tab| tab.active) {
            target.insert(vmux_ecs::Active);
        }
        target.remove::<(ArchivedPagePosition, ArchivedTabPage)>();
    }
}

struct ValidateExistingTopology {
    root: Entity,
    position: ArchivedPagePosition,
}

impl Command for ValidateExistingTopology {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut parent = Some(self.root);
        for (depth, step) in self.position.pane_path.iter().enumerate() {
            let Ok(existing) = (FindArchiveId {
                root: self.root,
                id: step.split_id.clone(),
            })
            .apply(world);
            if let Some(split) = existing {
                if world
                    .get::<Split>(split)
                    .is_none_or(|split| SplitAxis::from(split) != step.axis)
                    || world
                        .get::<ChildOf>(split)
                        .map(|relation| relation.parent())
                        != parent
                {
                    return Err("archive split has conflicting axis or parent".into());
                }
                if depth > 0 {
                    let previous = &self.position.pane_path[depth - 1];
                    if world
                        .get::<Order>(split)
                        .is_none_or(|order| order.0 != previous.child_index as u32)
                    {
                        return Err("archive split order conflicts".into());
                    }
                }
                let Ok(children) = OrderedChildren(split).apply(world);
                if children.len() != step.flex_weights.len() {
                    return Err("archive split child count conflicts".into());
                }
                for child in children {
                    let Some(order) = world.get::<Order>(child) else {
                        return Err("archive node order is missing".into());
                    };
                    let Some(weight) = step.flex_weights.get(order.0 as usize) else {
                        return Err("archive node order exceeds split".into());
                    };
                    if world
                        .get::<Weight>(child)
                        .is_none_or(|current| current.0 != *weight)
                    {
                        return Err("archive sibling weight conflicts".into());
                    }
                }
            }
            if let Some(parent) = parent {
                let order = depth
                    .checked_sub(1)
                    .map_or(0, |i| self.position.pane_path[i].child_index as u32);
                ValidateSlotReplacement {
                    parent,
                    order,
                    node: existing,
                }
                .apply(world)?;
            }
            parent = existing;
        }
        ValidateExistingLeaf {
            root: self.root,
            parent,
            position: self.position,
        }
        .apply(world)
    }
}

struct ValidateExistingLeaf {
    root: Entity,
    parent: Option<Entity>,
    position: ArchivedPagePosition,
}

impl Command for ValidateExistingLeaf {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Ok(existing) = (FindArchiveId {
            root: self.root,
            id: self.position.leaf_pane_id.clone(),
        })
        .apply(world);
        if let Some(leaf) = existing {
            if world.get::<Leaf>(leaf).is_none()
                || world.get::<ChildOf>(leaf).map(|relation| relation.parent()) != self.parent
            {
                return Err("archive leaf has conflicting identity or parent".into());
            }
            let order = self
                .position
                .pane_path
                .last()
                .map_or(0, |step| step.child_index as u32);
            if world
                .get::<Order>(leaf)
                .is_none_or(|current| current.0 != order)
            {
                return Err("archive leaf order conflicts".into());
            }
            let Ok(leaf_children) = OrderedChildren(leaf).apply(world);
            if leaf_children.iter().any(|page| {
                world
                    .get::<Order>(*page)
                    .is_some_and(|order| order.0 == self.position.stack_index as u32)
            }) {
                return Err("archive page order conflicts".into());
            }
        }
        if let Some(parent) = self.parent {
            let order = self
                .position
                .pane_path
                .last()
                .map_or(0, |step| step.child_index as u32);
            ValidateSlotReplacement {
                parent,
                order,
                node: existing,
            }
            .apply(world)?;
        }
        Ok(())
    }
}

struct MaterializePosition {
    root: Entity,
    position: ArchivedPagePosition,
}

impl Command for MaterializePosition {
    type Out = Result<Entity, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut parent = self.root;
        for (depth, step) in self.position.pane_path.iter().enumerate() {
            let Ok(split) = (FindArchiveId {
                root: self.root,
                id: step.split_id.clone(),
            })
            .apply(world);
            let split = match split {
                Some(split) => {
                    if world
                        .get::<Split>(split)
                        .is_none_or(|split| SplitAxis::from(split) != step.axis)
                        || world
                            .get::<ChildOf>(split)
                            .is_none_or(|relation| relation.parent() != parent)
                    {
                        return Err("archive split has conflicting axis or parent".into());
                    }
                    split
                }
                None => world
                    .spawn((
                        Id(step.split_id.clone()),
                        Split::from(step.axis),
                        ChildOf(parent),
                        Order(0),
                    ))
                    .id(),
            };
            if depth > 0 {
                let previous = &self.position.pane_path[depth - 1];
                ReplaceSlot {
                    parent,
                    order: previous.child_index as u32,
                    node: split,
                }
                .apply(world);
                world.entity_mut(split).insert((
                    Order(previous.child_index as u32),
                    Weight(previous.flex_weights[previous.child_index]),
                ));
            }
            for (index, weight) in step.flex_weights.iter().enumerate() {
                EnsureSlot {
                    parent: split,
                    order: index as u32,
                    weight: *weight,
                }
                .apply(world)?;
            }
            parent = split;
        }
        let id = if self.position.leaf_pane_id.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            self.position.leaf_pane_id.clone()
        };
        let Ok(existing_leaf) = (FindArchiveId {
            root: self.root,
            id: id.clone(),
        })
        .apply(world);
        let leaf = match existing_leaf {
            Some(leaf) => {
                if world.get::<Leaf>(leaf).is_none()
                    || world
                        .get::<ChildOf>(leaf)
                        .is_none_or(|relation| relation.parent() != parent)
                {
                    return Err("archive leaf has conflicting identity or parent".into());
                }
                leaf
            }
            None => world
                .spawn((Id(id), Leaf, ChildOf(parent), Order(0), Weight::default()))
                .id(),
        };
        if let Some(step) = self.position.pane_path.last() {
            ReplaceSlot {
                parent,
                order: step.child_index as u32,
                node: leaf,
            }
            .apply(world);
            world.entity_mut(leaf).insert((
                Order(step.child_index as u32),
                Weight(step.flex_weights[step.child_index]),
            ));
        }
        Ok(leaf)
    }
}

struct FindArchiveId {
    root: Entity,
    id: String,
}

impl Command for FindArchiveId {
    type Out = Result<Option<Entity>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut nodes = world.query::<(Entity, &Id)>();
        let candidates = nodes
            .iter(world)
            .filter_map(|(node, value)| (value.0 == self.id && node != self.root).then_some(node))
            .collect::<Vec<_>>();
        for node in candidates {
            let mut current = node;
            for _ in 0..128 {
                let Some(parent) = world.get::<ChildOf>(current) else {
                    break;
                };
                current = parent.parent();
                if current == self.root {
                    return Ok(Some(node));
                }
            }
        }
        Ok(None)
    }
}
