use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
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

#[derive(SystemParam)]
struct LayoutRoots<'w, 's> {
    contexts: Query<'w, 's, &'static LayoutContext>,
    primary: Query<'w, 's, Entity, (With<PrimaryViewport>, With<LayoutContext>)>,
    roots: Query<
        'w,
        's,
        (
            Entity,
            Option<Ref<'static, FlexViewport>>,
            Option<Ref<'static, ChildOf>>,
        ),
        With<Node>,
    >,
}

impl LayoutRoots<'_, '_> {
    fn root(&self, root: Entity, viewport: Option<&FlexViewport>) -> Option<LayoutContext> {
        if let Some(viewport) = viewport {
            return self.contexts.get(viewport.0).ok().copied();
        }
        if let Ok(local) = self.contexts.get(root) {
            return Some(*local);
        }
        let primary = self.primary.single().ok()?;
        self.contexts.get(primary).ok().copied()
    }

    fn explicit(&self, root: Entity, viewport: Option<&FlexViewport>) -> bool {
        viewport.is_some() || self.contexts.contains(root)
    }

    fn is_valid(context: &LayoutContext) -> bool {
        let size = context.physical_size;
        context.scale_factor.is_finite()
            && context.scale_factor > 0.0
            && size.is_finite()
            && size.x > 0.0
            && size.y > 0.0
    }

    pub(crate) fn candidates(&self) -> Vec<(Entity, Option<FlexViewport>, Option<Entity>)> {
        let mut out = Vec::new();
        if let Ok(chunks) = self.roots.contiguous_iter() {
            for (entities, viewports, parents) in chunks {
                let viewports = viewports.map(ContiguousRef::into_inner);
                let parents = parents.map(ContiguousRef::into_inner);
                for index in 0..entities.len() {
                    out.push((
                        entities[index],
                        viewports.map(|s| s[index]),
                        parents.map(|s| s[index].parent()),
                    ));
                }
            }
        } else {
            for (root, viewport, parent) in &self.roots {
                out.push((
                    root,
                    viewport.as_deref().copied(),
                    parent.map(|p| p.parent()),
                ));
            }
        }
        out
    }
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

fn compute(mut tree: FlexLayoutTree, roots: LayoutRoots, mut geometry: FlexGeometry) {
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
    let mut pending = EntityHashMap::default();
    for (root, viewport, parent) in roots.candidates() {
        let viewport_ref = viewport.as_ref();
        if let Some(parent_entity) = parent {
            if geometry.nodes.contains(parent_entity) {
                tree.detach_viewport(root);
                continue;
            }
            if !roots.explicit(root, viewport_ref) {
                tree.tree.contexts.remove(&root);
                continue;
            }
        }
        let Some(context) = roots.root(root, viewport_ref) else {
            tree.tree.contexts.remove(&root);
            continue;
        };
        if !LayoutRoots::is_valid(&context) {
            tree.tree.contexts.remove(&root);
            continue;
        }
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
                let current = &mut values[index];
                if current.size != next.size
                    || current.center != next.center
                    || current.inverse_scale_factor != next.inverse_scale_factor
                {
                    (current.size, current.center, current.inverse_scale_factor) =
                        (next.size, next.center, next.inverse_scale_factor);
                    if let Ok(row) = u32::try_from(index) {
                        ticks.reborrow().slice(row..row + 1).mark_all_as_changed();
                    }
                }
                if current.padding != next.padding {
                    current.padding = next.padding;
                }
            }
        }
    } else {
        for (entity, mut computed) in &mut geometry.out {
            let Some(&next) = pending.get(&entity) else {
                continue;
            };
            if computed.size != next.size
                || computed.center != next.center
                || computed.inverse_scale_factor != next.inverse_scale_factor
            {
                (
                    computed.size,
                    computed.center,
                    computed.inverse_scale_factor,
                ) = (next.size, next.center, next.inverse_scale_factor);
            }
            if computed.padding != next.padding {
                computed.bypass_change_detection().padding = next.padding;
            }
        }
    }
}
