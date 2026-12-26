use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::Vec2;

use crate::TaffyStyle;
use crate::computed::{ComputedNode, Insets};
use crate::node::Node;
use crate::tree::{FlexLayoutTree, FlexTree, LayoutContext};

#[derive(SystemParam)]
pub(crate) struct FlexGeometry<'w, 's> {
    pub(crate) nodes: Query<'w, 's, (Ref<'static, Node>, Option<Ref<'static, ChildOf>>)>,
    children: Query<'w, 's, Ref<'static, Children>>,
    pub(crate) out: Query<'w, 's, (Entity, &'static mut ComputedNode)>,
}

impl FlexGeometry<'_, '_> {
    pub(crate) fn sync_subtree(
        &self,
        tree: &mut FlexLayoutTree,
        entity: Entity,
        context: &LayoutContext,
        context_changed: bool,
    ) {
        let Ok((node, parent)) = self.nodes.get(entity) else {
            return;
        };
        let context_changed =
            context_changed || node.is_added() || parent.is_some_and(|parent| parent.is_changed());
        if context_changed || node.is_changed() {
            tree.upsert(entity, TaffyStyle::from((context, &*node)).0);
        }
        let Ok(children) = self.children.get(entity) else {
            return;
        };
        for child in children.iter() {
            self.sync_subtree(tree, child, context, context_changed);
        }
        if !tree.tree.entities.contains_key(&entity) {
            return;
        }
        let mut gained_a_child = false;
        for child in children.iter() {
            if let Ok((node, _)) = self.nodes.get(child)
                && node.is_added()
            {
                gained_a_child = true;
                break;
            }
        }
        if context_changed || node.is_added() || children.is_changed() || gained_a_child {
            let owned: Vec<Entity> = children.iter().collect();
            tree.set_children(entity, &owned);
            for child in &owned {
                if tree
                    .tree
                    .entities
                    .get(child)
                    .is_some_and(|node| node.viewport.is_some())
                {
                    tree.detach_viewport(*child);
                }
            }
        }
    }

    pub(crate) fn collect_computed(
        &self,
        tree: &FlexTree,
        inverse_scale_factor: f32,
        entity: Entity,
        parent_size: Vec2,
        parent_center: Vec2,
        pending: &mut EntityHashMap<ComputedNode>,
    ) {
        let Some(node) = tree.entities.get(&entity) else {
            return;
        };
        let Ok(layout) = tree.taffy.0.layout(node.id) else {
            return;
        };
        let size = Vec2::new(layout.size.width, layout.size.height);
        let location = Vec2::new(layout.location.x, layout.location.y);
        let padding = Insets {
            min: Vec2::new(layout.padding.left, layout.padding.top),
            max: Vec2::new(layout.padding.right, layout.padding.bottom),
        };
        let center = parent_center + location + 0.5 * (size - parent_size);
        pending.insert(
            entity,
            ComputedNode {
                size,
                center,
                padding,
                inverse_scale_factor,
            },
        );

        let Ok(kids) = self.children.get(entity) else {
            return;
        };
        for child in kids.iter() {
            self.collect_computed(tree, inverse_scale_factor, child, size, center, pending);
        }
    }
}
