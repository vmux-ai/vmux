use super::super::PaneSplitDirection;
use super::*;
use bevy_ecs::message::Messages;
use bevy_math::prelude::*;
use bevy_window::{ClosingWindow, PrimaryWindow};

fn place_pane(app: &mut App, parent: Entity, center: Vec2, size: Vec2) -> Entity {
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(parent),
            ComputedNode {
                size,
                center,
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(pane),
    ));
    pane
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ClosePlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<CloseStackRequest>()
    .add_message::<PageOpenRequest>();
    app
}

#[test]
fn force_pane_close_dispatches_pane_close_without_dialog() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<PaneCloseRequest>()
        .add_message::<CloseDialogResult>()
        .add_systems(Update, (process_force_closes, apply_dialog_results).chain());
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
            ForcePaneClose,
        ))
        .id();

    app.update();

    assert!(app.world().get::<ForcePaneClose>(pane).is_none());
    let closes: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PaneCloseRequest>>()
        .drain()
        .collect();
    assert_eq!(closes.len(), 1);
    assert_eq!(closes[0].0, pane);
}

#[test]
fn confirmed_close_dialog_dispatches_pane_close() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<PaneCloseRequest>()
        .add_message::<CloseDialogResult>()
        .add_systems(Update, apply_dialog_results);
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<CloseDialogResult>>()
        .write(CloseDialogResult {
            target: pane,
            confirmed: true,
        });
    app.update();

    let closes: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PaneCloseRequest>>()
        .drain()
        .collect();
    assert_eq!(closes.len(), 1);
    assert_eq!(closes[0].0, pane);
}

#[test]
fn closing_last_pane_delegates_to_the_stack_transition() {
    let mut app = app();
    let window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(pane),
    ));
    let stack = stack.id();
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(!app.world().entity(window).contains::<ClosingWindow>());
    let mut panes = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>();
    assert_eq!(panes.iter(app.world()).count(), 1);
    let mut stacks = app.world_mut().query_filtered::<Entity, With<Stack>>();
    assert_eq!(stacks.iter(app.world()).count(), 1);
    let requests = app
        .world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].stack, stack);
    assert_eq!(
        requests[0].reason,
        crate::stack::CloseStackReason::ResetPane
    );
}

#[test]
fn closing_pane_preserves_surviving_split_direction() {
    let mut app = app();
    app.world_mut().spawn(PrimaryWindow);
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            Node {
                flex_direction: Direction::Row,
                ..Default::default()
            },
            ChildOf(tab),
        ))
        .id();
    let left = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            Node {
                flex_direction: Direction::Column,
                ..Default::default()
            },
            ChildOf(root),
        ))
        .id();
    let left_top = place_pane(
        &mut app,
        left,
        Vec2::new(200.0, 200.0),
        Vec2::new(400.0, 400.0),
    );
    let left_bottom = place_pane(
        &mut app,
        left,
        Vec2::new(200.0, 600.0),
        Vec2::new(400.0, 400.0),
    );
    let right = place_pane(
        &mut app,
        root,
        Vec2::new(600.0, 400.0),
        Vec2::new(400.0, 800.0),
    );
    app.world_mut()
        .entity_mut(right)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(right).is_err());
    let split = app.world().get::<PaneSplit>(root).unwrap();
    assert_eq!(split.direction, PaneSplitDirection::Column);
    assert_eq!(
        app.world().get::<Node>(root).unwrap().flex_direction,
        Direction::Column
    );
    let leaves: Vec<Entity> = app.world().get::<Children>(root).unwrap().iter().collect();
    assert_eq!(leaves.len(), 2);
    assert!(leaves.contains(&left_top) && leaves.contains(&left_bottom));
}

#[test]
fn closing_one_of_three_siblings_keeps_split_intact() {
    let mut app = app();
    app.world_mut().spawn(PrimaryWindow);
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            Node {
                flex_direction: Direction::Row,
                ..Default::default()
            },
            ChildOf(tab),
        ))
        .id();
    let a = place_pane(
        &mut app,
        root,
        Vec2::new(200.0, 400.0),
        Vec2::new(400.0, 800.0),
    );
    let b = place_pane(
        &mut app,
        root,
        Vec2::new(600.0, 400.0),
        Vec2::new(400.0, 800.0),
    );
    let c = place_pane(
        &mut app,
        root,
        Vec2::new(1000.0, 400.0),
        Vec2::new(400.0, 800.0),
    );
    app.world_mut().entity_mut(a).insert(LastActivatedAt(10));
    app.world_mut().entity_mut(c).insert(LastActivatedAt(20));
    app.world_mut().entity_mut(b).insert(LastActivatedAt(30));
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(b).is_err());
    let split = app.world().get::<PaneSplit>(root).unwrap();
    assert_eq!(split.direction, PaneSplitDirection::Row);
    let children: Vec<Entity> = app.world().get::<Children>(root).unwrap().iter().collect();
    assert_eq!(children.len(), 2);
    assert!(children.contains(&a) && children.contains(&c));
    for survivor in [a, c] {
        assert!(
            app.world()
                .get::<Children>(survivor)
                .is_some_and(|children| {
                    children
                        .iter()
                        .any(|entity| app.world().get::<Stack>(entity).is_some())
                })
        );
    }
}

#[test]
fn collapsing_nested_split_preserves_pane_size_flex_grow() {
    let mut app = app();
    app.world_mut().spawn(PrimaryWindow);
    let tab = app
        .world_mut()
        .spawn((
            crate::tab::Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            Node {
                flex_direction: Direction::Row,
                ..Default::default()
            },
            ChildOf(tab),
        ))
        .id();
    let nested = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            PaneSize { flex_grow: 3.0 },
            Node {
                flex_grow: 3.0,
                flex_direction: Direction::Column,
                ..Default::default()
            },
            ChildOf(root),
        ))
        .id();
    let right = place_pane(
        &mut app,
        root,
        Vec2::new(800.0, 400.0),
        Vec2::new(400.0, 800.0),
    );
    let top = place_pane(
        &mut app,
        nested,
        Vec2::new(200.0, 200.0),
        Vec2::new(400.0, 400.0),
    );
    let bottom = place_pane(
        &mut app,
        nested,
        Vec2::new(200.0, 600.0),
        Vec2::new(400.0, 400.0),
    );
    app.world_mut().entity_mut(right).insert(LastActivatedAt(5));
    app.world_mut().entity_mut(top).insert(LastActivatedAt(10));
    app.world_mut()
        .entity_mut(bottom)
        .insert(LastActivatedAt(20));
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get::<PaneSplit>(nested).is_none());
    assert_eq!(app.world().get::<Node>(nested).unwrap().flex_grow, 3.0);
}

#[test]
fn close_requiring_confirmation_starts_dialog_in_same_frame() {
    let mut app = app();
    let tab = app
        .world_mut()
        .spawn((
            vmux_ecs::Active,
            crate::tab::Tab {
                name: String::new(),
                startup_dir: None,
            },
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(10), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), LastActivatedAt(10), ChildOf(pane)))
        .id();
    app.world_mut()
        .spawn((CloseRequiresConfirmation, ChildOf(stack)));

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);
    app.update();

    assert_eq!(
        app.world_mut()
            .query::<&CloseDialogOperation>()
            .iter(app.world())
            .count(),
        1
    );
    assert_eq!(
        app.world_mut()
            .query::<&MessageDialogSpec>()
            .iter(app.world())
            .count(),
        1
    );
}
