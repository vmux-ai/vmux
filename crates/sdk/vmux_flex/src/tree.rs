use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::Vec2;
use taffy::TaffyTree;
use taffy::style_helpers;

use crate::node::Node;

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LayoutContext {
    pub scale_factor: f32,
    pub physical_size: Vec2,
}

pub(crate) struct TaffyCell(pub(crate) TaffyTree<()>);

#[expect(
    unsafe_code,
    reason = "TaffyTree is Send as long as the calc feature is off"
)]
unsafe impl Send for TaffyCell {}

#[expect(
    unsafe_code,
    reason = "TaffyTree is Sync as long as the calc feature is off"
)]
unsafe impl Sync for TaffyCell {}

#[derive(Clone, Copy)]
pub(crate) struct FlexNode {
    pub(crate) id: taffy::NodeId,
    pub(crate) viewport: Option<taffy::NodeId>,
}

#[derive(Component, Default)]
pub struct FlexTree {
    pub(crate) taffy: TaffyCell,
    pub(crate) entities: EntityHashMap<FlexNode>,
    pub(crate) contexts: EntityHashMap<LayoutContext>,
}

impl Default for TaffyCell {
    fn default() -> Self {
        Self(TaffyTree::new())
    }
}

impl TaffyCell {
    fn create_viewport(&mut self, child: taffy::NodeId) -> Option<taffy::NodeId> {
        let style = taffy::Style {
            display: taffy::Display::Grid,
            size: taffy::Size {
                width: style_helpers::percent(1.0_f32),
                height: style_helpers::percent(1.0_f32),
            },
            align_items: Some(taffy::AlignItems::START),
            justify_items: Some(taffy::AlignItems::START),
            ..Default::default()
        };
        let viewport = self.0.new_leaf(style).ok()?;
        if self.0.add_child(viewport, child).is_err() {
            let _ = self.0.remove(viewport);
            return None;
        }
        Some(viewport)
    }
}

#[derive(SystemParam)]
pub(crate) struct FlexLayoutTree<'w, 's> {
    pub(crate) tree: Single<'w, 's, &'static mut FlexTree>,
    pub(crate) removed_nodes: RemovedComponents<'w, 's, Node>,
    pub(crate) removed_children: RemovedComponents<'w, 's, Children>,
}

impl FlexLayoutTree<'_, '_> {
    pub(crate) fn upsert(&mut self, entity: Entity, style: taffy::Style) {
        let tree: &mut FlexTree = &mut self.tree;
        match tree.entities.get(&entity) {
            Some(existing) => {
                let _ = tree.taffy.0.set_style(existing.id, style);
            }
            None => {
                let Ok(id) = tree.taffy.0.new_leaf(style) else {
                    return;
                };
                tree.entities
                    .insert(entity, FlexNode { id, viewport: None });
            }
        }
    }

    pub(crate) fn set_children(&mut self, entity: Entity, children: &[Entity]) {
        let tree: &mut FlexTree = &mut self.tree;
        let Some(parent) = tree.entities.get(&entity).copied() else {
            return;
        };
        let mut ids = Vec::with_capacity(children.len());
        for child in children {
            if let Some(node) = tree.entities.get(child) {
                ids.push(node.id);
            }
        }
        let _ = tree.taffy.0.set_children(parent.id, &ids);
    }

    pub(crate) fn remove(&mut self, entity: Entity) {
        let tree: &mut FlexTree = &mut self.tree;
        tree.contexts.remove(&entity);
        let Some(node) = tree.entities.remove(&entity) else {
            return;
        };
        if let Some(viewport) = node.viewport {
            let _ = tree.taffy.0.remove(viewport);
        }
        let _ = tree.taffy.0.remove(node.id);
    }

    pub(crate) fn detach_viewport(&mut self, entity: Entity) {
        let tree: &mut FlexTree = &mut self.tree;
        tree.contexts.remove(&entity);
        let Some(node) = tree.entities.get_mut(&entity) else {
            return;
        };
        let Some(viewport) = node.viewport.take() else {
            return;
        };
        let _ = tree.taffy.0.remove(viewport);
    }

    pub(crate) fn compute(&mut self, context: &LayoutContext, entity: Entity) {
        let tree: &mut FlexTree = &mut self.tree;
        let Some(node) = tree.entities.get(&entity).copied() else {
            return;
        };
        let viewport = match node.viewport {
            Some(viewport) => viewport,
            None => {
                let Some(viewport) = tree.taffy.create_viewport(node.id) else {
                    return;
                };
                tree.entities.entry(entity).and_modify(|slot| {
                    slot.viewport = Some(viewport);
                });
                viewport
            }
        };
        let available = taffy::Size {
            width: taffy::AvailableSpace::Definite(context.physical_size.x),
            height: taffy::AvailableSpace::Definite(context.physical_size.y),
        };
        let _ = tree.taffy.0.compute_layout(viewport, available);
    }
}
