use bevy_app::{App, Plugin, PostUpdate};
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
use write::GeometryWriter;

pub struct FlexPlugin;

impl Plugin for FlexPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlexTree>()
            .configure_sets(
                PostUpdate,
                (
                    LayoutSystems::Viewport,
                    LayoutSystems::Layout,
                    LayoutSystems::PostLayout,
                )
                    .chain(),
            )
            .add_systems(PostUpdate, compute.in_set(LayoutSystems::Layout));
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

type NodeQuery<'w, 's> = Query<'w, 's, (Ref<'static, Node>, Option<Ref<'static, ChildOf>>)>;
type RootQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static FlexViewport>,
        Option<&'static ChildOf>,
    ),
    With<Node>,
>;

#[derive(SystemParam)]
struct Viewports<'w, 's> {
    contexts: Query<'w, 's, &'static LayoutContext>,
    primary: Query<'w, 's, Entity, (With<PrimaryViewport>, With<LayoutContext>)>,
}

impl Viewports<'_, '_> {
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
        context.scale_factor.is_finite()
            && context.scale_factor > 0.0
            && context.physical_size.is_finite()
            && context.physical_size.x > 0.0
            && context.physical_size.y > 0.0
    }

    fn style_for(context: &LayoutContext, node: &Node) -> taffy::Style {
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
        }
    }
}

#[derive(SystemParam)]
struct NodeSync<'w, 's> {
    nodes: NodeQuery<'w, 's>,
    roots: RootQuery<'w, 's>,
}

impl NodeSync<'_, '_> {
    fn sync_subtree(
        &self,
        tree: &mut FlexLayoutTree,
        entity: Entity,
        context: &LayoutContext,
        context_changed: bool,
        children_q: &Query<Ref<Children>>,
    ) {
        let Ok((node, parent)) = self.nodes.get(entity) else {
            return;
        };
        let context_changed =
            context_changed || node.is_added() || parent.is_some_and(|parent| parent.is_changed());
        if context_changed || node.is_changed() {
            tree.upsert(entity, Viewports::style_for(context, &node));
        }
        let Ok(children) = children_q.get(entity) else {
            return;
        };
        for child in children.iter() {
            self.sync_subtree(tree, child, context, context_changed, children_q);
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
}

fn compute(
    mut tree: FlexLayoutTree,
    viewports: Viewports,
    sync: NodeSync,
    mut geometry: GeometryWriter,
) {
    let removed_children: Vec<Entity> = tree.removed_children.read().collect();
    for entity in removed_children {
        tree.set_children(entity, &[]);
    }
    let removed_nodes: Vec<Entity> = tree.removed_nodes.read().collect();
    for entity in removed_nodes {
        if !sync.nodes.contains(entity) {
            tree.remove(entity);
        }
    }
    for (root, viewport, parent) in &sync.roots {
        if let Some(parent) = parent {
            if sync.nodes.contains(parent.parent()) {
                tree.detach_viewport(root);
                continue;
            }
            if !viewports.explicit(root, viewport) {
                tree.tree.contexts.remove(&root);
                continue;
            }
        }
        let Some(context) = viewports.root(root, viewport) else {
            tree.tree.contexts.remove(&root);
            continue;
        };
        if !Viewports::is_valid(&context) {
            tree.tree.contexts.remove(&root);
            continue;
        }
        let context_changed = tree.tree.contexts.get(&root).copied() != Some(context);
        tree.tree.contexts.insert(root, context);
        sync.sync_subtree(
            &mut tree,
            root,
            &context,
            context_changed,
            &geometry.children,
        );
        tree.compute(&context, root);
        geometry.descend(
            &tree.tree,
            context.scale_factor.recip(),
            root,
            Vec2::ZERO,
            Vec2::ZERO,
        );
    }
}
