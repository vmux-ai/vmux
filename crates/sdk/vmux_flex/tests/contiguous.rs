use bevy_app::{App, PostUpdate};
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::{
    Changed, ChildOf, ContiguousMut, ContiguousRef, Entity, IntoScheduleConfigs, Query, Ref,
    ResMut, Resource,
};
use bevy_math::Vec2;
use vmux_flex::{
    ComputedNode, FlexDirection, FlexPlugin, LayoutContext, LayoutSystems, Node, NodeRect, UiRect,
    Val,
};

#[derive(Resource, Default)]
struct ChangedComputed(Vec<Entity>);

fn record_changed_computed(
    changed: Query<Entity, Changed<ComputedNode>>,
    mut recorded: ResMut<ChangedComputed>,
) {
    recorded.0 = changed.iter().collect();
}

#[test]
fn contiguous_slice_iteration_matches_standard_iteration_across_dense_layout_archetypes() {
    let mut app = App::new();
    app.add_plugins(FlexPlugin);

    let root = app
        .world_mut()
        .spawn((
            Node {
                width: Val::Px(300.0),
                height: Val::Px(100.0),
                flex_direction: FlexDirection::Row,
                ..Default::default()
            },
            LayoutContext {
                physical_size: Vec2::new(300.0, 100.0),
                scale_factor: 1.0,
            },
        ))
        .id();

    let mut children = Vec::new();
    for index in 0..6 {
        let child = app
            .world_mut()
            .spawn((
                Node {
                    width: Val::Px(50.0),
                    height: Val::Px(20.0 + index as f32 * 5.0),
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        children.push(child);
    }

    app.update();

    let world = app.world_mut();
    let mut query = world.query::<(Entity, Ref<Node>, &mut ComputedNode)>();
    let mut standard = EntityHashMap::default();
    for (entity, node, computed) in query.iter(world) {
        standard.insert(entity, (node.width, *computed));
    }

    let mut contiguous = EntityHashMap::default();
    let chunks = query
        .contiguous_iter_mut(world)
        .expect("vmux_flex layout archetypes must be dense/table storage");
    for (entities, nodes, mut computed) in chunks {
        let node_slice = ContiguousRef::into_inner(nodes);
        let computed_slice = ContiguousMut::bypass_change_detection(&mut computed);
        assert_eq!(entities.len(), node_slice.len());
        assert_eq!(entities.len(), computed_slice.len());
        for index in 0..entities.len() {
            contiguous.insert(
                entities[index],
                (node_slice[index].width, computed_slice[index]),
            );
        }
    }

    assert_eq!(contiguous.len(), standard.len());
    assert_eq!(contiguous, standard);

    for (index, &child) in children.iter().enumerate() {
        let rect = NodeRect::from(contiguous[&child].1);
        assert_eq!(rect.min(), Vec2::new(index as f32 * 50.0, 0.0));
        assert_eq!(rect.size, Vec2::new(50.0, 20.0 + index as f32 * 5.0));
    }
}

#[test]
fn contiguous_writeback_marks_only_changed_geometry_and_skips_padding_only_updates() {
    let mut app = App::new();
    app.add_plugins(FlexPlugin)
        .init_resource::<ChangedComputed>()
        .add_systems(
            PostUpdate,
            record_changed_computed.in_set(LayoutSystems::PostLayout),
        );

    let first_root = app
        .world_mut()
        .spawn((
            Node {
                width: Val::Px(200.0),
                height: Val::Px(100.0),
                ..Default::default()
            },
            LayoutContext {
                physical_size: Vec2::new(200.0, 100.0),
                scale_factor: 1.0,
            },
        ))
        .id();
    let second_root = app
        .world_mut()
        .spawn((
            Node {
                width: Val::Px(120.0),
                height: Val::Px(80.0),
                ..Default::default()
            },
            LayoutContext {
                physical_size: Vec2::new(120.0, 80.0),
                scale_factor: 1.0,
            },
        ))
        .id();

    app.update();
    assert!(
        app.world()
            .resource::<ChangedComputed>()
            .0
            .contains(&first_root)
    );
    assert!(
        app.world()
            .resource::<ChangedComputed>()
            .0
            .contains(&second_root)
    );

    app.update();
    assert!(app.world().resource::<ChangedComputed>().0.is_empty());

    app.world_mut()
        .get_mut::<Node>(first_root)
        .expect("first root node")
        .width = Val::Px(150.0);
    app.update();

    assert_eq!(
        app.world().resource::<ChangedComputed>().0,
        vec![first_root]
    );
    assert_eq!(
        app.world()
            .get::<ComputedNode>(first_root)
            .expect("first computed")
            .size,
        Vec2::new(150.0, 100.0)
    );

    app.world_mut()
        .get_mut::<Node>(second_root)
        .expect("second root node")
        .padding = UiRect::all(Val::Px(6.0));
    app.update();

    assert!(app.world().resource::<ChangedComputed>().0.is_empty());
    assert_eq!(
        app.world()
            .get::<ComputedNode>(second_root)
            .expect("second computed")
            .padding
            .min,
        Vec2::splat(6.0)
    );
}
