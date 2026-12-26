use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::Vec2;

use crate::LayoutRoots;
use crate::computed::{ComputedNode, Insets};
use crate::node::Node;
use crate::tree::{FlexLayoutTree, FlexTree, LayoutContext};

#[derive(SystemParam)]
pub(crate) struct FlexGeometry<'w, 's> {
    pub(crate) nodes: Query<'w, 's, (Ref<'static, Node>, Option<Ref<'static, ChildOf>>)>,
    children: Query<'w, 's, Ref<'static, Children>>,
    out: Query<'w, 's, &'static mut ComputedNode>,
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
            tree.upsert(entity, LayoutRoots::style_for(context, &node));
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

    pub(crate) fn descend(
        &mut self,
        tree: &FlexTree,
        inverse_scale_factor: f32,
        entity: Entity,
        parent_size: Vec2,
        parent_center: Vec2,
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

        if let Ok(mut computed) = self.out.get_mut(entity) {
            if computed.size != size
                || computed.center != center
                || computed.inverse_scale_factor != inverse_scale_factor
            {
                computed.size = size;
                computed.center = center;
                computed.inverse_scale_factor = inverse_scale_factor;
            }
            if computed.padding != padding {
                computed.bypass_change_detection().padding = padding;
            }
        }

        let Ok(kids) = self.children.get(entity) else {
            return;
        };
        let children = kids.iter().collect::<Vec<_>>();
        for child in children {
            self.descend(tree, inverse_scale_factor, child, size, center);
        }
    }
}
