#![cfg(feature = "display")]

use std::mem;

use bevy_app::{App, Update};
use bevy_ecs::prelude::{Entity, IntoScheduleConfigs, MessageReader, Query, ResMut, Resource};
use bevy_ecs::system::RunSystemOnce;
use vmux_window::display::{
    DisplayBackend, DisplayBounds, DisplayChanged, DisplayConnected, DisplayDisconnected,
    DisplayId, DisplayInfo, DisplayName, DisplayPlugin, DisplayPointHit, DisplayQuery,
    DisplayRefreshRate, DisplayScaleFactor, DisplaySet, DisplaySnapshot, DisplayWorkArea,
    PrimaryDisplay, RefreshDisplaysRequest, SortedDisplays,
};

#[derive(Resource, Default)]
struct RecordedEvents {
    connected: Vec<(DisplayId, Entity)>,
    changed: Vec<(DisplayId, Entity)>,
    disconnected: Vec<DisplayId>,
}

fn capture_connected(mut reader: MessageReader<DisplayConnected>, mut log: ResMut<RecordedEvents>) {
    for event in reader.read() {
        log.connected.push((event.id.clone(), event.entity));
    }
}

fn capture_changed(mut reader: MessageReader<DisplayChanged>, mut log: ResMut<RecordedEvents>) {
    for event in reader.read() {
        log.changed.push((event.id.clone(), event.entity));
    }
}

fn capture_disconnected(
    mut reader: MessageReader<DisplayDisconnected>,
    mut log: ResMut<RecordedEvents>,
) {
    for event in reader.read() {
        log.disconnected.push(event.id.clone());
    }
}

fn build_app(initial: Vec<DisplaySnapshot>) -> App {
    let mut app = App::new();
    app.insert_resource(DisplayBackend::Scripted(initial))
        .init_resource::<RecordedEvents>()
        .add_plugins(DisplayPlugin)
        .add_systems(
            Update,
            (capture_connected, capture_changed, capture_disconnected).after(DisplaySet::Reconcile),
        );
    app
}

fn make_snapshot(
    id: &str,
    name: &str,
    bounds: DisplayBounds,
    scale: f32,
    refresh: Option<f32>,
    is_primary: bool,
) -> DisplaySnapshot {
    DisplaySnapshot {
        id: DisplayId(id.to_string()),
        name: DisplayName(name.to_string()),
        bounds,
        work_area: DisplayWorkArea {
            x: bounds.x,
            y: bounds.y + 25,
            width: bounds.width,
            height: bounds.height.saturating_sub(25),
        },
        scale_factor: DisplayScaleFactor(scale),
        refresh_rate: DisplayRefreshRate(refresh),
        is_primary,
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> DisplayBounds {
    DisplayBounds {
        x,
        y,
        width,
        height,
    }
}

fn drain_events(app: &mut App) -> RecordedEvents {
    let mut log = app.world_mut().resource_mut::<RecordedEvents>();
    mem::take(&mut *log)
}

#[test]
fn spawns_initial_displays_and_emits_connected_events() {
    let primary = make_snapshot(
        "disp-1",
        "Built-in Retina",
        rect(0, 0, 1512, 982),
        2.0,
        Some(120.0),
        true,
    );
    let secondary = make_snapshot(
        "disp-2",
        "Studio Display",
        rect(1512, 0, 2560, 1440),
        2.0,
        Some(60.0),
        false,
    );

    let mut app = build_app(vec![primary.clone(), secondary.clone()]);
    app.update();

    let events = drain_events(&mut app);
    assert_eq!(events.connected.len(), 2);
    assert!(events.changed.is_empty());
    assert!(events.disconnected.is_empty());

    let summary = app
        .world_mut()
        .run_system_once(|displays: Query<DisplayQuery>| {
            let primary_info = displays
                .iter()
                .find(|item| item.is_primary)
                .map(DisplayInfo::from)
                .expect("primary display");
            let target_id = DisplayId("disp-2".to_string());
            let by_id = displays
                .iter()
                .find(|item| item.id == &target_id)
                .map(DisplayInfo::from)
                .expect("secondary display");
            let all_ids: Vec<String> = SortedDisplays::from(&displays)
                .0
                .into_iter()
                .map(|info| info.id.0.clone())
                .collect();
            (
                primary_info.id.clone(),
                primary_info.name.clone(),
                primary_info.bounds,
                primary_info.work_area,
                primary_info.scale_factor,
                primary_info.refresh_rate,
                primary_info.is_primary,
                by_id.id.clone(),
                by_id.is_primary,
                all_ids,
            )
        })
        .expect("run displays query");

    assert_eq!(summary.0, primary.id);
    assert_eq!(summary.1, primary.name);
    assert_eq!(summary.2, primary.bounds);
    assert_eq!(summary.3, primary.work_area);
    assert_eq!(summary.4, primary.scale_factor);
    assert_eq!(summary.5, primary.refresh_rate);
    assert!(summary.6);
    assert_eq!(summary.7, secondary.id);
    assert!(!summary.8);
    assert_eq!(summary.9, vec!["disp-1".to_string(), "disp-2".to_string()]);
}

#[test]
fn switches_primary_display_and_updates_components() {
    let first = make_snapshot("a", "Main", rect(0, 0, 1920, 1080), 1.0, Some(60.0), true);
    let second = make_snapshot(
        "b",
        "Side",
        rect(1920, 0, 2560, 1440),
        2.0,
        Some(60.0),
        false,
    );

    let mut app = build_app(vec![first, second]);
    app.update();
    let initial = drain_events(&mut app);
    let entity_a = initial
        .connected
        .iter()
        .find(|(id, _)| id.0 == "a")
        .map(|(_, e)| *e)
        .expect("entity a");
    let entity_b = initial
        .connected
        .iter()
        .find(|(id, _)| id.0 == "b")
        .map(|(_, e)| *e)
        .expect("entity b");

    assert!(app.world().get::<PrimaryDisplay>(entity_a).is_some());
    assert!(app.world().get::<PrimaryDisplay>(entity_b).is_none());

    let updated_a = make_snapshot(
        "a",
        "Main",
        rect(-1920, 0, 1920, 1080),
        1.5,
        Some(75.0),
        false,
    );
    let updated_b = make_snapshot("b", "Side", rect(0, 0, 2560, 1440), 2.0, Some(120.0), true);
    *app.world_mut().resource_mut::<DisplayBackend>() =
        DisplayBackend::Scripted(vec![updated_a.clone(), updated_b]);
    app.world_mut().write_message(RefreshDisplaysRequest);
    app.update();

    let events = drain_events(&mut app);
    assert!(events.connected.is_empty());
    assert!(events.disconnected.is_empty());
    assert_eq!(events.changed.len(), 2);
    assert!(
        events
            .changed
            .contains(&(DisplayId("a".to_string()), entity_a))
    );
    assert!(
        events
            .changed
            .contains(&(DisplayId("b".to_string()), entity_b))
    );

    assert!(app.world().get::<PrimaryDisplay>(entity_a).is_none());
    assert!(app.world().get::<PrimaryDisplay>(entity_b).is_some());
    assert_eq!(
        app.world().get::<DisplayBounds>(entity_a),
        Some(&updated_a.bounds)
    );
    assert_eq!(
        app.world().get::<DisplayScaleFactor>(entity_a),
        Some(&DisplayScaleFactor(1.5))
    );
    assert_eq!(
        app.world().get::<DisplayRefreshRate>(entity_b),
        Some(&DisplayRefreshRate(Some(120.0)))
    );

    let primary_id = app
        .world_mut()
        .run_system_once(|displays: Query<DisplayQuery>| {
            displays
                .iter()
                .find(|item| item.is_primary)
                .map(|item| item.id.clone())
        })
        .expect("query primary");
    assert_eq!(primary_id, Some(DisplayId("b".to_string())));

    app.world_mut().write_message(RefreshDisplaysRequest);
    app.update();
    let noop = drain_events(&mut app);
    assert!(noop.connected.is_empty());
    assert!(noop.changed.is_empty());
    assert!(noop.disconnected.is_empty());
}

#[test]
fn disconnects_removed_displays_and_connects_hotplugged_displays() {
    let first = make_snapshot(
        "d1",
        "Primary",
        rect(0, 0, 1920, 1080),
        1.0,
        Some(60.0),
        true,
    );
    let second = make_snapshot(
        "d2",
        "External",
        rect(1920, 0, 2560, 1440),
        2.0,
        None,
        false,
    );

    let mut app = build_app(vec![first.clone(), second]);
    app.update();
    let initial = drain_events(&mut app);
    let entity_d2 = initial
        .connected
        .iter()
        .find(|(id, _)| id.0 == "d2")
        .map(|(_, e)| *e)
        .expect("entity d2");

    let third = make_snapshot(
        "d3",
        "Ultrawide",
        rect(-3440, 0, 3440, 1440),
        1.0,
        Some(144.0),
        false,
    );
    *app.world_mut().resource_mut::<DisplayBackend>() =
        DisplayBackend::Scripted(vec![first, third.clone()]);
    app.world_mut().write_message(RefreshDisplaysRequest);
    app.update();

    let events = drain_events(&mut app);
    assert_eq!(events.disconnected, vec![DisplayId("d2".to_string())]);
    assert_eq!(events.connected.len(), 1);
    assert_eq!(events.connected[0].0, third.id);
    assert!(events.changed.is_empty());
    assert!(app.world().get_entity(entity_d2).is_err());

    let remaining = app
        .world_mut()
        .run_system_once(|displays: Query<DisplayQuery>| {
            let d2 = DisplayId("d2".to_string());
            let d3 = DisplayId("d3".to_string());
            let missing = !displays.iter().any(|item| item.id == &d2);
            let found_d3 = displays.iter().any(|item| item.id == &d3);
            let count = SortedDisplays::from(&displays).0.len();
            (missing, found_d3, count)
        })
        .expect("query remaining");
    assert_eq!(remaining, (true, true, 2));
}

#[test]
fn resolves_display_at_across_multi_monitor_and_negative_coordinates() {
    let left = make_snapshot(
        "left",
        "Left",
        rect(-1920, 0, 1920, 1080),
        1.0,
        Some(60.0),
        false,
    );
    let center = make_snapshot(
        "center",
        "Center",
        rect(0, 0, 2560, 1440),
        2.0,
        Some(120.0),
        true,
    );
    let above = make_snapshot(
        "above",
        "Above",
        rect(0, -1080, 1920, 1080),
        1.0,
        Some(60.0),
        false,
    );

    let mut app = build_app(vec![left, center, above]);
    app.update();

    let results = app
        .world_mut()
        .run_system_once(|displays: Query<DisplayQuery>| {
            let lookup = |x: i32, y: i32| {
                displays
                    .iter()
                    .find(|item| DisplayPointHit::from((*item.bounds, x, y)).0)
                    .map(|item| item.id.0.clone())
            };
            vec![
                lookup(-1920, 0),
                lookup(-1, 1079),
                lookup(-1921, 500),
                lookup(0, 0),
                lookup(2559, 1439),
                lookup(2560, 0),
                lookup(0, -1080),
                lookup(1919, -1),
                lookup(1920, -500),
                lookup(-500, -500),
            ]
        })
        .expect("query display_at");

    assert_eq!(
        results,
        vec![
            Some("left".to_string()),
            Some("left".to_string()),
            None,
            Some("center".to_string()),
            Some("center".to_string()),
            None,
            Some("above".to_string()),
            Some("above".to_string()),
            None,
            None,
        ]
    );
}

#[test]
fn native_backend_runs_without_panicking() {
    let mut app = App::new();
    app.add_plugins(DisplayPlugin);
    app.update();

    app.world_mut().write_message(RefreshDisplaysRequest);
    app.update();

    let count = app
        .world_mut()
        .run_system_once(|displays: Query<DisplayQuery>| SortedDisplays::from(&displays).0.len())
        .expect("query native displays");
    assert!(count < 64);
}
