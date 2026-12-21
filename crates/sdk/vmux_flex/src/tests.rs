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
