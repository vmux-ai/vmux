use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::Vec2;
use taffy::style_helpers;

pub use computed::{ComputedNode, ComputedNodeOps, Insets, LogicalComputedNode};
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
        JustifyContent, LayoutContext, LayoutSystems, LogicalComputedNode, Node, PositionType,
        PrimaryViewport, UiRect, Val, Visibility,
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
    roots: RootQuery,
    mut removed_nodes: RemovedComponents<Node>,
    mut removed_children: RemovedComponents<Children>,
    mut geometry: GeometryWriter,
) {
    for entity in removed_children.read() {
        tree.set_children(entity, &[]);
    }
    for entity in removed_nodes.read() {
        if !sync.nodes.contains(entity) {
            tree.remove(entity);
        }
    }
    for (root, viewport, parent) in &roots {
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness(App);

    impl Harness {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(FlexPlugin);
            Self(app)
        }

        fn root(&mut self, size: Vec2, scale: f32, node: Node) -> Entity {
            self.0
                .world_mut()
                .spawn((
                    node,
                    LayoutContext {
                        physical_size: size,
                        scale_factor: scale,
                    },
                ))
                .id()
        }

        fn fill() -> Node {
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..Default::default()
            }
        }

        fn rect(&self, entity: Entity) -> ComputedNode {
            *self.0.world().get::<ComputedNode>(entity).unwrap()
        }
    }

    #[test]
    fn adding_layout_to_a_lifecycle_owner_refreshes_its_existing_subtree_dpi() {
        let mut fixture = Harness::new();
        let root = fixture.root(Vec2::new(800.0, 600.0), 1.0, Harness::fill());
        let owner = fixture.0.world_mut().spawn(ChildOf(root)).id();
        let child = fixture
            .0
            .world_mut()
            .spawn((
                Node {
                    width: Val::Px(20.0),
                    height: Val::Px(10.0),
                    ..Default::default()
                },
                LayoutContext {
                    physical_size: Vec2::new(400.0, 300.0),
                    scale_factor: 2.0,
                },
                ChildOf(owner),
            ))
            .id();
        fixture.0.update();
        assert_eq!(fixture.rect(child).size, Vec2::new(40.0, 20.0));
        fixture.0.world_mut().entity_mut(owner).insert(Node {
            width: Val::Px(100.0),
            height: Val::Px(100.0),
            ..Default::default()
        });
        fixture.0.update();
        assert_eq!(fixture.rect(child).size, Vec2::new(20.0, 10.0));
        assert_eq!(
            LogicalComputedNode::from(fixture.rect(child)).0.size,
            Vec2::new(20.0, 10.0)
        );
        fixture.0.world_mut().entity_mut(owner).remove::<Node>();
        fixture.0.update();
        assert_eq!(fixture.rect(child).size, Vec2::new(40.0, 20.0));
        assert_eq!(
            LogicalComputedNode::from(fixture.rect(child)).0.size,
            Vec2::new(20.0, 10.0)
        );
    }

    #[test]
    fn independent_viewports_preserve_physical_and_logical_geometry() {
        let mut fixture = Harness::new();
        let first = fixture.root(Vec2::new(800.0, 600.0), 1.0, Harness::fill());
        let viewport = fixture
            .0
            .world_mut()
            .spawn(LayoutContext {
                physical_size: Vec2::new(1200.0, 900.0),
                scale_factor: 2.0,
            })
            .id();
        let second = fixture
            .0
            .world_mut()
            .spawn((Harness::fill(), FlexViewport(viewport)))
            .id();
        fixture.0.update();
        assert_eq!(fixture.rect(first).size, Vec2::new(800.0, 600.0));
        assert_eq!(fixture.rect(second).size, Vec2::new(1200.0, 900.0));
        assert_eq!(
            LogicalComputedNode::from(fixture.rect(second)).0.size,
            Vec2::new(600.0, 450.0)
        );
        fixture
            .0
            .world_mut()
            .get_mut::<LayoutContext>(viewport)
            .unwrap()
            .physical_size = Vec2::new(1600.0, 1000.0);
        fixture.0.update();
        assert_eq!(
            LogicalComputedNode::from(fixture.rect(second)).0.size,
            Vec2::new(800.0, 500.0)
        );
        assert_eq!(fixture.rect(first).size, Vec2::new(800.0, 600.0));
        let valid = *fixture.0.world().get::<LayoutContext>(viewport).unwrap();
        for invalid in [
            LayoutContext {
                scale_factor: 0.0,
                ..valid
            },
            LayoutContext {
                scale_factor: f32::NAN,
                ..valid
            },
            LayoutContext {
                physical_size: Vec2::splat(f32::INFINITY),
                ..valid
            },
        ] {
            fixture.0.world_mut().entity_mut(viewport).insert(invalid);
            fixture.0.update();
            assert_eq!(fixture.rect(second).size, Vec2::new(1600.0, 1000.0));
            assert_eq!(
                LogicalComputedNode::from(fixture.rect(second)).0.size,
                Vec2::new(800.0, 500.0)
            );
        }
    }

    #[test]
    fn reparenting_refreshes_subtree_dpi_and_releases_the_old_viewport() {
        let mut fixture = Harness::new();
        let source = fixture.root(
            Vec2::splat(1000.0),
            2.0,
            Node {
                width: Val::Px(100.0),
                height: Val::Px(50.0),
                ..Default::default()
            },
        );
        let child = fixture
            .0
            .world_mut()
            .spawn((
                Node {
                    width: Val::Px(20.0),
                    height: Val::Px(10.0),
                    ..Default::default()
                },
                ChildOf(source),
            ))
            .id();
        let first = fixture.root(Vec2::splat(1000.0), 1.0, Harness::fill());
        let second = fixture.root(Vec2::splat(1000.0), 3.0, Harness::fill());
        fixture.0.update();
        let count = fixture
            .0
            .world()
            .resource::<FlexTree>()
            .taffy
            .0
            .total_node_count();
        assert_eq!(fixture.rect(child).size, Vec2::new(40.0, 20.0));
        for (parent, scale) in [(first, 1.0), (second, 3.0)] {
            fixture
                .0
                .world_mut()
                .entity_mut(source)
                .insert(ChildOf(parent));
            fixture.0.update();
            assert_eq!(fixture.rect(child).size, Vec2::new(20.0, 10.0) * scale);
            assert_eq!(
                LogicalComputedNode::from(fixture.rect(child)).0.size,
                Vec2::new(20.0, 10.0)
            );
            assert_eq!(
                fixture
                    .0
                    .world()
                    .resource::<FlexTree>()
                    .taffy
                    .0
                    .total_node_count(),
                count - 1
            );
            assert!(
                !fixture
                    .0
                    .world()
                    .resource::<FlexTree>()
                    .contexts
                    .contains_key(&source)
            );
        }
        fixture.0.world_mut().entity_mut(source).remove::<ChildOf>();
        fixture.0.update();
        assert_eq!(fixture.rect(child).size, Vec2::new(40.0, 20.0));
        fixture.0.world_mut().entity_mut(source).despawn();
        fixture.0.update();
        assert_eq!(
            fixture
                .0
                .world()
                .resource::<FlexTree>()
                .taffy
                .0
                .total_node_count(),
            count - 3
        );
    }

    #[test]
    fn explicit_context_supports_a_non_layout_lifecycle_parent() {
        let mut fixture = Harness::new();
        let owner = fixture.0.world_mut().spawn(Name::new("Application")).id();
        let root = fixture.root(Vec2::new(640.0, 480.0), 2.0, Harness::fill());
        fixture
            .0
            .world_mut()
            .entity_mut(root)
            .insert(ChildOf(owner));
        fixture.0.update();
        assert_eq!(
            LogicalComputedNode::from(fixture.rect(root)).0.size,
            Vec2::new(320.0, 240.0)
        );
    }

    #[test]
    fn resuming_a_paused_viewport_adopts_style_and_hierarchy_changes() {
        let mut fixture = Harness::new();
        let root = fixture.root(Vec2::splat(400.0), 1.0, Harness::fill());
        let child = fixture
            .0
            .world_mut()
            .spawn((
                Node {
                    width: Val::Px(30.0),
                    height: Val::Px(10.0),
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        fixture.0.update();
        fixture
            .0
            .world_mut()
            .get_mut::<LayoutContext>(root)
            .unwrap()
            .scale_factor = 0.0;
        fixture.0.world_mut().get_mut::<Node>(child).unwrap().width = Val::Px(70.0);
        let added = fixture
            .0
            .world_mut()
            .spawn((
                Node {
                    width: Val::Px(20.0),
                    height: Val::Px(10.0),
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        fixture.0.update();
        assert_eq!(fixture.rect(child).size.x, 30.0);
        fixture
            .0
            .world_mut()
            .get_mut::<LayoutContext>(root)
            .unwrap()
            .scale_factor = 1.0;
        fixture.0.update();
        assert_eq!(fixture.rect(child).size.x, 70.0);
        assert_eq!(fixture.rect(added).size.x, 20.0);
        assert_eq!(ComputedNodeOps(&fixture.rect(added)).min().x, 70.0);
    }

    #[test]
    fn ambiguous_fallback_pauses_and_explicit_missing_viewports_do_not_fall_back() {
        let mut fixture = Harness::new();
        let first = fixture
            .0
            .world_mut()
            .spawn((
                PrimaryViewport,
                LayoutContext {
                    physical_size: Vec2::splat(500.0),
                    scale_factor: 1.0,
                },
            ))
            .id();
        let root = fixture.0.world_mut().spawn(Harness::fill()).id();
        fixture.0.update();
        fixture.0.world_mut().spawn((
            PrimaryViewport,
            LayoutContext {
                physical_size: Vec2::splat(1000.0),
                scale_factor: 1.0,
            },
        ));
        fixture.0.update();
        assert_eq!(fixture.rect(root).size, Vec2::splat(500.0));
        fixture.0.world_mut().entity_mut(first).despawn();
        fixture.0.update();
        assert_eq!(fixture.rect(root).size, Vec2::splat(1000.0));
        fixture
            .0
            .world_mut()
            .entity_mut(root)
            .insert(FlexViewport(first));
        fixture.0.world_mut().get_mut::<Node>(root).unwrap().width = Val::Px(10.0);
        fixture.0.update();
        assert_eq!(fixture.rect(root).size, Vec2::splat(1000.0));
    }
}
