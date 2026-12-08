use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use taffy::TaffyTree;
use taffy::style_helpers;

use crate::node::{AlignItems, Display, FlexDirection, JustifyContent, Node, PositionType, Val};

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LayoutContext {
    pub scale_factor: f32,
    pub physical_size: Vec2,
}

pub struct LayoutContextOps<'a>(pub &'a LayoutContext);

impl LayoutContextOps<'_> {
    pub fn is_valid(&self) -> bool {
        self.0.scale_factor.is_finite()
            && self.0.scale_factor > 0.0
            && self.0.physical_size.is_finite()
            && self.0.physical_size.x > 0.0
            && self.0.physical_size.y > 0.0
    }

    pub fn style_for(&self, node: &Node) -> taffy::Style {
        taffy::Style {
            display: match node.display {
                Display::Flex => taffy::Display::Flex,
                Display::None => taffy::Display::None,
            },
            position: match node.position_type {
                PositionType::Relative => taffy::Position::Relative,
                PositionType::Absolute => taffy::Position::Absolute,
            },
            flex_direction: match node.flex_direction {
                FlexDirection::Row => taffy::FlexDirection::Row,
                FlexDirection::Column => taffy::FlexDirection::Column,
            },
            align_items: match node.align_items {
                AlignItems::Default => None,
                AlignItems::Stretch => Some(taffy::AlignItems::STRETCH),
            },
            justify_content: match node.justify_content {
                JustifyContent::Default => None,
                JustifyContent::Stretch => Some(taffy::JustifyContent::STRETCH),
            },
            inset: taffy::Rect {
                left: self.length_percentage_auto(node.left),
                right: self.length_percentage_auto(node.right),
                top: self.length_percentage_auto(node.top),
                bottom: self.length_percentage_auto(node.bottom),
            },
            padding: taffy::Rect {
                left: self.length_percentage(node.padding.left),
                right: self.length_percentage(node.padding.right),
                top: self.length_percentage(node.padding.top),
                bottom: self.length_percentage(node.padding.bottom),
            },
            flex_grow: node.flex_grow,
            flex_shrink: node.flex_shrink,
            flex_basis: self.dimension(node.flex_basis),
            size: taffy::Size {
                width: self.dimension(node.width),
                height: self.dimension(node.height),
            },
            min_size: taffy::Size {
                width: self.length_percentage_auto(node.min_width),
                height: self.length_percentage_auto(node.min_height),
            },
            gap: taffy::Size {
                width: self.length_percentage(node.column_gap),
                height: self.length_percentage(node.row_gap),
            },
            ..Default::default()
        }
    }

    fn length_percentage_auto(&self, value: Val) -> taffy::LengthPercentageAuto {
        match value {
            Val::Auto => style_helpers::auto(),
            Val::Px(px) => style_helpers::length(self.0.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        }
    }

    fn length_percentage(&self, value: Val) -> taffy::LengthPercentage {
        match value {
            Val::Auto => style_helpers::length(0.0_f32),
            Val::Px(px) => style_helpers::length(self.0.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        }
    }

    fn dimension(&self, value: Val) -> taffy::Dimension {
        self.length_percentage_auto(value).into()
    }
}

struct TaffyCell(TaffyTree<()>);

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
struct FlexNode {
    id: taffy::NodeId,
    viewport: Option<taffy::NodeId>,
}

#[derive(Resource, Default)]
pub struct FlexTree {
    taffy: TaffyCell,
    entities: EntityHashMap<FlexNode>,
    contexts: EntityHashMap<LayoutContext>,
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

pub struct FlexTreeOps<'a>(pub &'a FlexTree);

impl<'a> FlexTreeOps<'a> {
    pub fn contains(&self, entity: Entity) -> bool {
        self.0.entities.contains_key(&entity)
    }

    pub fn has_viewport(&self, entity: Entity) -> bool {
        self.0
            .entities
            .get(&entity)
            .is_some_and(|node| node.viewport.is_some())
    }

    pub fn layout_of(&self, entity: Entity) -> Option<&'a taffy::Layout> {
        let node = self.0.entities.get(&entity)?;
        self.0.taffy.0.layout(node.id).ok()
    }

    pub fn context(&self, root: Entity) -> Option<LayoutContext> {
        self.0.contexts.get(&root).copied()
    }

    #[cfg(test)]
    pub(crate) fn node_count(&self) -> usize {
        self.0.taffy.0.total_node_count()
    }
}

pub struct FlexTreeMut<'a>(pub &'a mut FlexTree);

impl FlexTreeMut<'_> {
    pub fn upsert(&mut self, context: &LayoutContext, entity: Entity, node: &Node) {
        let style = LayoutContextOps(context).style_for(node);
        match self.0.entities.get(&entity) {
            Some(existing) => {
                let _ = self.0.taffy.0.set_style(existing.id, style);
            }
            None => {
                let Ok(id) = self.0.taffy.0.new_leaf(style) else {
                    return;
                };
                self.0
                    .entities
                    .insert(entity, FlexNode { id, viewport: None });
            }
        }
    }

    pub fn set_children(&mut self, entity: Entity, children: &[Entity]) {
        let Some(parent) = self.0.entities.get(&entity).copied() else {
            return;
        };
        let mut ids = Vec::with_capacity(children.len());
        for child in children {
            if let Some(node) = self.0.entities.get(child) {
                ids.push(node.id);
            }
        }
        let _ = self.0.taffy.0.set_children(parent.id, &ids);
    }

    pub fn remove(&mut self, entity: Entity) {
        self.0.contexts.remove(&entity);
        let Some(node) = self.0.entities.remove(&entity) else {
            return;
        };
        if let Some(viewport) = node.viewport {
            let _ = self.0.taffy.0.remove(viewport);
        }
        let _ = self.0.taffy.0.remove(node.id);
    }

    pub fn detach_viewport(&mut self, entity: Entity) {
        self.0.contexts.remove(&entity);
        let Some(node) = self.0.entities.get_mut(&entity) else {
            return;
        };
        let Some(viewport) = node.viewport.take() else {
            return;
        };
        let _ = self.0.taffy.0.remove(viewport);
    }

    pub fn compute(&mut self, context: &LayoutContext, entity: Entity) {
        let Some(node) = self.0.entities.get(&entity).copied() else {
            return;
        };
        let viewport = match node.viewport {
            Some(viewport) => viewport,
            None => {
                let Some(viewport) = self.0.taffy.create_viewport(node.id) else {
                    return;
                };
                self.0.entities.entry(entity).and_modify(|slot| {
                    slot.viewport = Some(viewport);
                });
                viewport
            }
        };
        let available = taffy::Size {
            width: taffy::AvailableSpace::Definite(context.physical_size.x),
            height: taffy::AvailableSpace::Definite(context.physical_size.y),
        };
        let _ = self.0.taffy.0.compute_layout(viewport, available);
    }

    pub(crate) fn invalidate(&mut self, root: Entity) {
        self.0.contexts.remove(&root);
    }

    pub fn set_context(&mut self, root: Entity, context: LayoutContext) {
        self.0.contexts.insert(root, context);
    }
}
