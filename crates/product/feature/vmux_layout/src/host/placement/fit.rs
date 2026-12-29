use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_flex::LogicalComputedNode;

use crate::pane::{
    PaneBundle, PaneSplitBundle, PaneSplitDirection, SpawnCounter, SpawnSeq, SplitEntrance,
};

use super::query::PlacementTopology;

const MIN_AUTO_SPLIT_WIDTH: f32 = 960.0;

pub(super) struct TouchPane(pub(super) Entity);

impl Command for TouchPane {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut max_seq = 0;
        for sequence in world.query::<&SpawnSeq>().iter(world) {
            max_seq = max_seq.max(sequence.0);
        }
        let next = if let Ok(mut counter) = world.query::<&mut SpawnCounter>().single_mut(world) {
            counter.0 = counter.0.max(max_seq) + 1;
            Some(counter.0)
        } else {
            None
        };
        if let Some(next) = next
            && let Ok(mut entity) = world.get_entity_mut(self.0)
        {
            entity.insert(SpawnSeq(next));
        }
    }
}

pub(super) struct SplitPane {
    pub(super) anchor: Entity,
    pub(super) target: Entity,
    pub(super) direction: PaneSplitDirection,
    pub(super) stacks: Vec<Entity>,
    pub(super) focus: bool,
    pub(super) split: bool,
    pub(super) before: bool,
}

impl Command for SplitPane {
    type Out = ();

    fn apply(self, world: &mut World) {
        let entrance = SplitEntrance {
            direction: self.direction,
            before: self.before,
        };
        if self.split {
            let activity = self
                .focus
                .then(LastActivatedAt::now)
                .unwrap_or(LastActivatedAt(0));
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert((PaneBundle::default(), activity, entrance));
                if !self.before {
                    target.insert(ChildOf(self.anchor));
                }
            }
            if self.before
                && let Ok(mut anchor) = world.get_entity_mut(self.anchor)
            {
                anchor.insert_children(0, &[self.target]);
            }
            TouchPane(self.target).apply(world);
            return;
        }
        let now = LastActivatedAt::now().0;
        let (existing_activity, new_activity) = if self.focus {
            (LastActivatedAt(now.saturating_sub(1)), LastActivatedAt(now))
        } else {
            (LastActivatedAt(now), LastActivatedAt(0))
        };
        let new_bundle = (
            PaneBundle::default(),
            new_activity,
            entrance,
            ChildOf(self.anchor),
        );
        let existing_bundle = (
            PaneBundle::default(),
            existing_activity,
            ChildOf(self.anchor),
        );
        let holder = if self.before {
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert(new_bundle);
            }
            world.spawn(existing_bundle).id()
        } else {
            let existing = world.spawn(existing_bundle).id();
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert(new_bundle);
            }
            existing
        };
        for tab in self.stacks {
            if let Ok(mut entity) = world.get_entity_mut(tab) {
                entity.insert(ChildOf(holder));
            }
        }
        if let Ok(mut anchor) = world.get_entity_mut(self.anchor) {
            anchor.insert(PaneSplitBundle::from(self.direction));
        }
        TouchPane(holder).apply(world);
        TouchPane(self.target).apply(world);
    }
}

impl<'w, 's>
    TryFrom<(
        Entity,
        Entity,
        Option<PaneSplitDirection>,
        bool,
        &PlacementTopology<'w, 's>,
    )> for SplitPane
{
    type Error = ();

    fn try_from(
        (anchor, dst, explicit, horizontal_only, topology): (
            Entity,
            Entity,
            Option<PaneSplitDirection>,
            bool,
            &PlacementTopology<'w, 's>,
        ),
    ) -> Result<Self, Self::Error> {
        let direction = explicit.unwrap_or_else(|| {
            let mut current = dst;
            let mut scale = Vec2::ONE;
            let mut size = Vec2::ZERO;
            for _ in 0..128 {
                if let Ok(node) = topology.nodes.get(current)
                    && node.size != Vec2::ZERO
                {
                    size = node.size * scale;
                    break;
                }
                let Ok(parent) = topology.parents.get(current) else {
                    break;
                };
                let parent = parent.parent();
                if let Ok(split) = topology.splits.get(parent) {
                    let mut total = 0.0;
                    if let Ok(children) = topology.children.get(parent) {
                        for child in children {
                            if topology.panes.contains(*child) {
                                total += topology.weights.get(*child).map_or(1.0, |s| s.flex_grow);
                            }
                        }
                    }
                    let weight = topology.weights.get(current).map_or(1.0, |s| s.flex_grow);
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
        if !horizontal_only || direction == PaneSplitDirection::Row {
            let tab = topology.tab(anchor);
            let width = if let Some(tab) = tab
                && let Ok(node) = topology.nodes.get(tab)
                && LogicalComputedNode::from(node).0.size.x > 0.0
            {
                LogicalComputedNode::from(node).0.size.x
            } else {
                let mut root = anchor;
                while let Ok(parent) = topology.parents.get(root) {
                    let next = parent.parent();
                    if !topology.panes.contains(next) {
                        break;
                    }
                    root = next;
                }
                let root_width = topology
                    .nodes
                    .get(root)
                    .map_or(0.0, |n| LogicalComputedNode::from(n).0.size.x);
                if root_width <= 0.0 {
                    0.0
                } else {
                    let mut siblings = 0.0;
                    if let Some(tab) = tab
                        && let Ok(children) = topology.children.get(tab)
                    {
                        for child in children {
                            if topology.panes.contains(*child)
                                && let Ok(cn) = topology.nodes.get(*child)
                            {
                                siblings += LogicalComputedNode::from(cn).0.size.x;
                            }
                        }
                    }
                    siblings.max(root_width)
                }
            };
            if width > 0.0 && width < MIN_AUTO_SPLIT_WIDTH {
                return Err(());
            }
        }
        Ok(Self {
            anchor: dst,
            target: Entity::PLACEHOLDER,
            direction,
            stacks: Vec::new(),
            focus: false,
            split: topology.is_split(dst),
            before: false,
        })
    }
}
