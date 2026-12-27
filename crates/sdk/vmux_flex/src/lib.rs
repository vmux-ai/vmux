use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use taffy::style_helpers;

pub use computed::{ComputedNode, Insets, LogicalComputedNode, NodeRect};
pub use node::{
    AlignItems, Display, FlexDirection, JustifyContent, Node, PositionType, UiRect, Val,
};
use tree::FlexLayoutTree;
pub use tree::{FlexTree, LayoutContext};
pub use visibility::{Visibility, VisibilityOps};
#[cfg(feature = "window")]
pub use window::WindowViewportPlugin;
use write::FlexGeometry;

pub struct FlexPlugin;

impl Plugin for FlexPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (
                LayoutSystems::Viewport,
                LayoutSystems::Layout,
                LayoutSystems::PostLayout,
            )
                .chain(),
        )
        .add_systems(PostUpdate, compute.in_set(LayoutSystems::Layout));
        if app
            .world_mut()
            .query_filtered::<Entity, With<FlexTree>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Flex tree"), FlexTree::default()));
        }
    }
}

pub mod computed;
pub mod node;
#[cfg(test)]
mod tests;
pub mod tree;
pub mod visibility;
#[cfg(feature = "window")]
pub mod window;
mod write;

pub mod prelude {
    #[cfg(feature = "window")]
    pub use crate::WindowViewportPlugin;
    pub use crate::{
        AlignItems, ComputedNode, Display, FlexDirection, FlexPlugin, FlexViewport, Insets,
        JustifyContent, LayoutContext, LayoutSystems, LogicalComputedNode, Node, NodeRect,
        PositionType, PrimaryViewport, UiRect, Val, Visibility,
    };
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlexViewport(pub Entity);

#[derive(Component)]
pub struct PrimaryViewport;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutSystems {
    Viewport,
    Layout,
    PostLayout,
}

pub(crate) struct TaffyStyle(pub(crate) taffy::Style);

impl From<(&LayoutContext, &Node)> for TaffyStyle {
    fn from((context, node): (&LayoutContext, &Node)) -> Self {
        let lpa = |value| match value {
            Val::Auto => style_helpers::auto(),
            Val::Px(px) => style_helpers::length(context.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        };
        let lp = |value| match value {
            Val::Auto => style_helpers::length(0.0_f32),
            Val::Px(px) => style_helpers::length(context.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        };
        Self(taffy::Style {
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
                left: lpa(node.left),
                right: lpa(node.right),
                top: lpa(node.top),
                bottom: lpa(node.bottom),
            },
            padding: taffy::Rect {
                left: lp(node.padding.left),
                right: lp(node.padding.right),
                top: lp(node.padding.top),
                bottom: lp(node.padding.bottom),
            },
            flex_grow: node.flex_grow,
            flex_shrink: node.flex_shrink,
            flex_basis: lpa(node.flex_basis).into(),
            size: taffy::Size {
                width: lpa(node.width).into(),
                height: lpa(node.height).into(),
            },
            min_size: taffy::Size {
                width: lpa(node.min_width),
                height: lpa(node.min_height),
            },
            gap: taffy::Size {
                width: lp(node.column_gap),
                height: lp(node.row_gap),
            },
            ..Default::default()
        })
    }
}

fn compute(
    mut tree: FlexLayoutTree,
    contexts: Query<&LayoutContext>,
    primary: Query<Entity, (With<PrimaryViewport>, With<LayoutContext>)>,
    roots: Query<(Entity, Option<Ref<FlexViewport>>, Option<Ref<ChildOf>>), With<Node>>,
    mut geometry: FlexGeometry,
) {
    let removed_children: Vec<Entity> = tree.removed_children.read().collect();
    for entity in removed_children {
        tree.set_children(entity, &[]);
    }
    let removed_nodes: Vec<Entity> = tree.removed_nodes.read().collect();
    for entity in removed_nodes {
        if !geometry.nodes.contains(entity) {
            tree.remove(entity);
        }
    }
    let primary_context = primary
        .single()
        .ok()
        .and_then(|entity| contexts.get(entity).ok().copied());
    let mut pending = EntityHashMap::default();
    for (root, viewport, parent) in &roots {
        let viewport = viewport.as_deref().copied();
        if let Some(parent_entity) = parent.map(|p| p.parent()) {
            if geometry.nodes.contains(parent_entity) {
                tree.detach_viewport(root);
                continue;
            }
            if viewport.is_none() && !contexts.contains(root) {
                tree.tree.contexts.remove(&root);
                continue;
            }
        }
        let context = match viewport {
            Some(v) => contexts.get(v.0).ok().copied(),
            None => contexts.get(root).ok().copied().or(primary_context),
        }
        .filter(|ctx| {
            let s = ctx.physical_size;
            ctx.scale_factor.is_finite()
                && ctx.scale_factor > 0.0
                && s.is_finite()
                && s.x > 0.0
                && s.y > 0.0
        });
        let Some(context) = context else {
            tree.tree.contexts.remove(&root);
            continue;
        };
        let context_changed = tree.tree.contexts.get(&root).copied() != Some(context);
        tree.tree.contexts.insert(root, context);
        geometry.sync_subtree(&mut tree, root, &context, context_changed);
        tree.compute(&context, root);
        geometry.collect_computed(
            &tree.tree,
            context.scale_factor.recip(),
            root,
            Vec2::ZERO,
            Vec2::ZERO,
            &mut pending,
        );
    }
    if pending.is_empty() {
        return;
    }
    if let Ok(chunks) = geometry.out.contiguous_iter_mut() {
        for (entities, computed) in chunks {
            let (values, mut ticks) = ContiguousMut::bypass_change_detection_split(computed);
            for (index, &entity) in entities.iter().enumerate() {
                let Some(&next) = pending.get(&entity) else {
                    continue;
                };
                let cur = &mut values[index];
                if (cur.size, cur.center, cur.inverse_scale_factor)
                    != (next.size, next.center, next.inverse_scale_factor)
                {
                    (cur.size, cur.center, cur.inverse_scale_factor) =
                        (next.size, next.center, next.inverse_scale_factor);
                    if let Ok(row) = u32::try_from(index) {
                        ticks.reborrow().slice(row..row + 1).mark_all_as_changed();
                    }
                }
                if cur.padding != next.padding {
                    cur.padding = next.padding;
                }
            }
        }
    } else {
        for (entity, mut cur) in &mut geometry.out {
            let Some(&next) = pending.get(&entity) else {
                continue;
            };
            if (cur.size, cur.center, cur.inverse_scale_factor)
                != (next.size, next.center, next.inverse_scale_factor)
            {
                (cur.size, cur.center, cur.inverse_scale_factor) =
                    (next.size, next.center, next.inverse_scale_factor);
            }
            if cur.padding != next.padding {
                cur.bypass_change_detection().padding = next.padding;
            }
        }
    }
}
