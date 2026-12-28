#![cfg(feature = "tui")]

use std::mem;

use bevy_app::App;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::prelude::{Entity, EntityEvent, On, ResMut, Resource};
use bevy_math::Vec2;
use vmux_flex::{ComputedNode, Display, Node, Visibility};
use vmux_ui::tui::{
    AutoFocus, FocusCause, FocusClear, FocusDirection, FocusGained, FocusLost, FocusNavigate,
    FocusRequest, FocusRing, TabGroup, TabIndex, TuiFocusPlugin,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordedEvent {
    Gained(Entity, FocusCause),
    Lost(Entity),
}

#[derive(Resource, Default)]
struct FocusLog(Vec<RecordedEvent>);

fn record_gained(trigger: On<FocusGained>, mut log: ResMut<FocusLog>) {
    log.0
        .push(RecordedEvent::Gained(trigger.event_target(), trigger.cause));
}

fn record_lost(trigger: On<FocusLost>, mut log: ResMut<FocusLog>) {
    log.0.push(RecordedEvent::Lost(trigger.event_target()));
}

fn build_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(TuiFocusPlugin)
        .init_resource::<FocusLog>()
        .add_observer(record_gained)
        .add_observer(record_lost);
    let ring = app.world_mut().spawn(FocusRing::default()).id();
    (app, ring)
}

fn take_log(app: &mut App) -> Vec<RecordedEvent> {
    mem::take(&mut app.world_mut().resource_mut::<FocusLog>().0)
}

fn current_focus(app: &App, ring: Entity) -> Option<Entity> {
    app.world().get::<FocusRing>(ring).and_then(|r| r.current)
}

#[test]
fn tab_navigation_orders_by_group_and_tab_index_and_wraps_bidirectionally() {
    let (mut app, ring) = build_app();
    let second_group = app
        .world_mut()
        .spawn((
            TabGroup {
                order: 2,
                modal: false,
            },
            ChildOf(ring),
        ))
        .id();
    let first_group = app
        .world_mut()
        .spawn((
            TabGroup {
                order: 1,
                modal: false,
            },
            ChildOf(ring),
        ))
        .id();

    let b = app
        .world_mut()
        .spawn((TabIndex(10), ChildOf(first_group)))
        .id();
    let a = app
        .world_mut()
        .spawn((TabIndex(1), ChildOf(first_group)))
        .id();
    let hidden = app
        .world_mut()
        .spawn((TabIndex(2), Visibility::Hidden, ChildOf(first_group)))
        .id();
    let unfocusable = app
        .world_mut()
        .spawn((TabIndex(-1), ChildOf(first_group)))
        .id();
    let collapsed = app
        .world_mut()
        .spawn((
            TabIndex(3),
            Node {
                display: Display::None,
                ..Default::default()
            },
            ChildOf(first_group),
        ))
        .id();
    let c = app
        .world_mut()
        .spawn((TabIndex(0), ChildOf(second_group)))
        .id();

    let _ = (hidden, collapsed);

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    assert_eq!(current_focus(&app, ring), Some(a));
    assert!(app.world().get::<FocusRing>(ring).unwrap().visible);

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    assert_eq!(current_focus(&app, ring), Some(b));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    assert_eq!(current_focus(&app, ring), Some(c));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    assert_eq!(current_focus(&app, ring), Some(a));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Previous,
    });
    assert_eq!(current_focus(&app, ring), Some(c));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::First,
    });
    assert_eq!(current_focus(&app, ring), Some(a));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Last,
    });
    assert_eq!(current_focus(&app, ring), Some(c));

    app.world_mut().trigger(FocusRequest {
        target: unfocusable,
        cause: FocusCause::Pressed,
    });
    assert_eq!(current_focus(&app, ring), Some(unfocusable));
    assert!(!app.world().get::<FocusRing>(ring).unwrap().visible);
}

#[test]
fn modal_tab_group_traps_navigation_and_autofocus_propagates_events() {
    let (mut app, ring) = build_app();
    let main_group = app
        .world_mut()
        .spawn((
            TabGroup {
                order: 0,
                modal: false,
            },
            ChildOf(ring),
        ))
        .id();
    let background = app
        .world_mut()
        .spawn((TabIndex(0), ChildOf(main_group)))
        .id();
    let modal_group = app
        .world_mut()
        .spawn((
            TabGroup {
                order: 1,
                modal: true,
            },
            ChildOf(ring),
        ))
        .id();
    let first_modal = app
        .world_mut()
        .spawn((TabIndex(0), AutoFocus, ChildOf(modal_group)))
        .id();
    let second_modal = app
        .world_mut()
        .spawn((TabIndex(1), ChildOf(modal_group)))
        .id();

    assert_eq!(current_focus(&app, ring), Some(first_modal));
    let log = take_log(&mut app);
    assert!(log.contains(&RecordedEvent::Gained(first_modal, FocusCause::Auto)));
    assert!(log.contains(&RecordedEvent::Gained(modal_group, FocusCause::Auto)));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    app.world_mut().flush();
    assert_eq!(current_focus(&app, ring), Some(second_modal));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::Next,
    });
    app.world_mut().flush();
    assert_eq!(current_focus(&app, ring), Some(first_modal));
    assert_ne!(current_focus(&app, ring), Some(background));
    take_log(&mut app);

    app.world_mut().trigger(FocusClear { ring });
    app.world_mut().flush();
    assert_eq!(current_focus(&app, ring), None);
    let lost_log = take_log(&mut app);
    assert!(lost_log.contains(&RecordedEvent::Lost(first_modal)));
    assert!(lost_log.contains(&RecordedEvent::Lost(modal_group)));
}

#[test]
fn spatial_directional_navigation_moves_across_computed_node_grid() {
    let (mut app, ring) = build_app();
    let spawn_cell = |app: &mut App, x: f32, y: f32| {
        app.world_mut()
            .spawn((
                TabIndex(0),
                ComputedNode {
                    center: Vec2::new(x, y),
                    size: Vec2::new(10.0, 4.0),
                    ..Default::default()
                },
                ChildOf(ring),
            ))
            .id()
    };
    let top_left = spawn_cell(&mut app, 10.0, 10.0);
    let top_right = spawn_cell(&mut app, 40.0, 10.0);
    let bottom_left = spawn_cell(&mut app, 10.0, 30.0);
    let bottom_right = spawn_cell(&mut app, 40.0, 30.0);

    app.world_mut().trigger(FocusRequest {
        target: top_left,
        cause: FocusCause::Navigated,
    });
    assert_eq!(current_focus(&app, ring), Some(top_left));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::East,
    });
    assert_eq!(current_focus(&app, ring), Some(top_right));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::South,
    });
    assert_eq!(current_focus(&app, ring), Some(bottom_right));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::West,
    });
    assert_eq!(current_focus(&app, ring), Some(bottom_left));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::North,
    });
    assert_eq!(current_focus(&app, ring), Some(top_left));

    app.world_mut().trigger(FocusNavigate {
        ring,
        direction: FocusDirection::North,
    });
    assert_eq!(current_focus(&app, ring), Some(top_left));
}

#[test]
fn despawning_focused_entity_clears_focus_ring_and_emits_focus_lost() {
    let (mut app, ring) = build_app();
    let button = app
        .world_mut()
        .spawn((TabIndex(0), AutoFocus, ChildOf(ring)))
        .id();
    assert_eq!(current_focus(&app, ring), Some(button));
    take_log(&mut app);

    app.world_mut().entity_mut(button).despawn();

    assert_eq!(current_focus(&app, ring), None);
    let log = take_log(&mut app);
    assert!(log.contains(&RecordedEvent::Lost(button)));
}
