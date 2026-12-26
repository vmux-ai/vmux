use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_inspect::{
    DEFAULT_MAX_EVENT_LOG, ExportInspectJsonRequest, InspectOverlayPlugin, InspectOverlaySet,
    InspectOverlayState, InspectSnapshot, InspectSnapshotUpdated, InspectTab,
    RecordInspectEventRequest, RefreshInspectSnapshotRequest, SelectInspectEntityRequest,
    SetInspectFilterRequest, SetInspectTabRequest, ToggleInspectOverlayRequest,
};
use vmux_time::Clock;

#[derive(Component)]
struct Health;

#[derive(Component)]
struct PlayerMarker;

#[derive(Component)]
struct EnemyMarker;

#[derive(Resource, Default)]
struct Scoreboard;

#[derive(Resource, Default)]
struct ReceivedMessages(Vec<InspectSnapshotUpdated>);

#[derive(Resource, Default)]
struct ObservedEvents(Vec<InspectSnapshotUpdated>);

fn collect_messages(
    mut reader: MessageReader<InspectSnapshotUpdated>,
    mut out: ResMut<ReceivedMessages>,
) {
    for event in reader.read() {
        out.0.push(*event);
    }
}

fn observe_updates(trigger: On<InspectSnapshotUpdated>, mut out: ResMut<ObservedEvents>) {
    out.0.push(*trigger.event());
}

fn test_app() -> App {
    let mut app = App::new();
    app.insert_resource(Clock::fake(1_700_000_000_000))
        .init_resource::<ReceivedMessages>()
        .init_resource::<ObservedEvents>()
        .add_plugins(InspectOverlayPlugin)
        .add_systems(Update, collect_messages.after(InspectOverlaySet::Snapshot))
        .add_observer(observe_updates);
    app
}

fn overlay_state(app: &mut App) -> InspectOverlayState {
    let world = app.world_mut();
    world
        .query::<&InspectOverlayState>()
        .single(world)
        .unwrap()
        .clone()
}

fn overlay_snapshot(app: &mut App) -> InspectSnapshot {
    let world = app.world_mut();
    world
        .query::<&InspectSnapshot>()
        .single(world)
        .unwrap()
        .clone()
}

#[test]
fn overlay_toggle_tab_filter_and_entity_selection_update_state() {
    let mut app = test_app();

    let initial = overlay_state(&mut app);
    assert!(!initial.open);
    assert_eq!(initial.active_tab, InspectTab::Entities);
    assert!(initial.filter_query.is_empty());
    assert_eq!(initial.selected_entity, None);
    assert_eq!(initial.max_event_log, DEFAULT_MAX_EVENT_LOG);

    let target = app.world_mut().spawn(Name::new("FocusedPane")).id();
    app.world_mut().write_message(ToggleInspectOverlayRequest);
    app.world_mut().write_message(SetInspectTabRequest {
        tab: InspectTab::Resources,
    });
    app.world_mut().write_message(SetInspectFilterRequest {
        query: "pane".to_string(),
    });
    app.world_mut().write_message(SelectInspectEntityRequest {
        entity_bits: Some(target.to_bits()),
    });
    app.update();

    let state = overlay_state(&mut app);
    assert!(state.open);
    assert_eq!(state.active_tab, InspectTab::Resources);
    assert_eq!(state.filter_query, "pane");
    assert_eq!(state.selected_entity, Some(target.to_bits()));

    app.world_mut().write_message(ToggleInspectOverlayRequest);
    app.world_mut().write_message(SetInspectTabRequest {
        tab: InspectTab::Performance,
    });
    app.world_mut()
        .write_message(SelectInspectEntityRequest { entity_bits: None });
    app.update();

    let state = overlay_state(&mut app);
    assert!(!state.open);
    assert_eq!(state.active_tab, InspectTab::Performance);
    assert_eq!(state.selected_entity, None);
}

#[test]
fn live_world_introspection_captures_named_entities_components_and_resources_deterministically() {
    let mut app = test_app();
    app.init_resource::<Scoreboard>();

    let hero = app
        .world_mut()
        .spawn((Name::new("Hero"), Health, PlayerMarker))
        .id();
    let goblin = app
        .world_mut()
        .spawn((Name::new("Goblin"), Health, EnemyMarker))
        .id();
    let unnamed = app.world_mut().spawn(Health).id();

    app.world_mut().write_message(RefreshInspectSnapshotRequest);
    app.update();

    let snapshot = overlay_snapshot(&mut app);
    assert_eq!(snapshot.revision, 1);
    assert_eq!(snapshot.entity_count, snapshot.entities.len());
    assert!(snapshot.entity_count >= 3);

    let bits: Vec<u64> = snapshot.entities.iter().map(|e| e.entity_bits).collect();
    let mut sorted_bits = bits.clone();
    sorted_bits.sort();
    assert_eq!(bits, sorted_bits);

    let hero_row = snapshot
        .entities
        .iter()
        .find(|row| row.entity_bits == hero.to_bits())
        .expect("hero entity captured");
    assert_eq!(hero_row.name.as_deref(), Some("Hero"));
    assert_eq!(hero_row.component_count, 3);
    assert_eq!(
        hero_row.components,
        vec![
            "Health".to_string(),
            "Name".to_string(),
            "PlayerMarker".to_string(),
        ]
    );

    let goblin_row = snapshot
        .entities
        .iter()
        .find(|row| row.entity_bits == goblin.to_bits())
        .expect("goblin entity captured");
    assert_eq!(goblin_row.name.as_deref(), Some("Goblin"));
    assert_eq!(goblin_row.component_count, 3);

    let unnamed_row = snapshot
        .entities
        .iter()
        .find(|row| row.entity_bits == unnamed.to_bits())
        .expect("unnamed entity captured");
    assert_eq!(unnamed_row.name, None);
    assert_eq!(unnamed_row.components, vec!["Health".to_string()]);

    let resource_names: Vec<&str> = snapshot
        .resources
        .iter()
        .map(|row| row.type_name.as_str())
        .collect();
    let mut sorted_resources = resource_names.clone();
    sorted_resources.sort();
    assert_eq!(resource_names, sorted_resources);
    assert!(resource_names.contains(&"Scoreboard"));
    assert!(resource_names.contains(&"Clock"));
    assert!(snapshot.entities.iter().any(|row| {
        row.components.iter().any(|c| c == "InspectOverlayState")
            && row.components.iter().any(|c| c == "InspectSnapshot")
    }));
}

#[test]
fn substring_filter_scopes_entities_and_resources_case_insensitively() {
    let mut app = test_app();
    app.init_resource::<Scoreboard>();

    let hero = app
        .world_mut()
        .spawn((Name::new("AlphaHero"), PlayerMarker))
        .id();
    let _other = app
        .world_mut()
        .spawn((Name::new("BetaVillain"), EnemyMarker))
        .id();

    app.world_mut().write_message(SetInspectFilterRequest {
        query: "alphahero".to_string(),
    });
    app.world_mut().write_message(RefreshInspectSnapshotRequest);
    app.update();

    let snapshot = overlay_snapshot(&mut app);
    assert_eq!(snapshot.entity_count, 1);
    assert_eq!(snapshot.entities.len(), 1);
    assert_eq!(snapshot.entities[0].entity_bits, hero.to_bits());
    assert_eq!(snapshot.entities[0].name.as_deref(), Some("AlphaHero"));

    app.world_mut().write_message(SetInspectFilterRequest {
        query: "enemymarker".to_string(),
    });
    app.world_mut().write_message(RefreshInspectSnapshotRequest);
    app.update();

    let snapshot = overlay_snapshot(&mut app);
    assert_eq!(snapshot.entity_count, 1);
    assert_eq!(snapshot.entities[0].name.as_deref(), Some("BetaVillain"));

    app.world_mut().write_message(SetInspectFilterRequest {
        query: "score".to_string(),
    });
    app.world_mut().write_message(RefreshInspectSnapshotRequest);
    app.update();

    let snapshot = overlay_snapshot(&mut app);
    assert!(snapshot.entities.is_empty());
    assert_eq!(snapshot.resources.len(), 1);
    assert_eq!(snapshot.resources[0].type_name, "Scoreboard");
}

#[test]
fn event_ring_uses_clock_and_enforces_max_event_log() {
    let mut app = test_app();
    let world = app.world_mut();
    world
        .query::<&mut InspectOverlayState>()
        .single_mut(world)
        .unwrap()
        .max_event_log = 3;

    for idx in 1..=5 {
        app.world_mut().write_message(RecordInspectEventRequest {
            kind: "Domain".to_string(),
            summary: format!("event-{idx}"),
        });
        app.update();
        app.world()
            .resource::<Clock>()
            .advance(Duration::from_millis(250));
    }

    let snapshot = overlay_snapshot(&mut app);
    assert_eq!(snapshot.recent_events.len(), 3);
    let seqs: Vec<u64> = snapshot.recent_events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![3, 4, 5]);
    let summaries: Vec<&str> = snapshot
        .recent_events
        .iter()
        .map(|e| e.summary.as_str())
        .collect();
    assert_eq!(summaries, vec!["event-3", "event-4", "event-5"]);
    let timestamps: Vec<u64> = snapshot
        .recent_events
        .iter()
        .map(|e| e.timestamp_ms)
        .collect();
    assert_eq!(
        timestamps,
        vec![1_700_000_000_500, 1_700_000_000_750, 1_700_000_001_000]
    );

    let world = app.world_mut();
    world
        .query::<&mut InspectOverlayState>()
        .single_mut(world)
        .unwrap()
        .max_event_log = 0;
    app.update();
    assert!(overlay_snapshot(&mut app).recent_events.is_empty());
}

#[test]
fn json_export_round_trips_snapshot_and_delivers_message_and_observer_updates() {
    let mut app = test_app();
    app.init_resource::<Scoreboard>();
    let node = app
        .world_mut()
        .spawn((Name::new("ExportNode"), Health))
        .id();

    app.update();
    assert!(app.world().resource::<ReceivedMessages>().0.is_empty());
    assert!(app.world().resource::<ObservedEvents>().0.is_empty());

    app.world_mut().write_message(RecordInspectEventRequest {
        kind: "Lifecycle".to_string(),
        summary: "bootstrapped".to_string(),
    });
    app.world_mut().write_message(RefreshInspectSnapshotRequest);
    app.world_mut().write_message(ExportInspectJsonRequest);
    app.update();

    let snapshot = overlay_snapshot(&mut app);
    assert_eq!(snapshot.revision, 1);
    let entity_count = snapshot.entity_count;
    let json = snapshot
        .json_export
        .as_deref()
        .expect("json export populated");
    let decoded: InspectSnapshot = serde_json::from_str(json).expect("valid snapshot json");
    assert_eq!(decoded.revision, snapshot.revision);
    assert_eq!(decoded.entity_count, entity_count);
    assert_eq!(decoded.entities, snapshot.entities);
    assert_eq!(decoded.resources, snapshot.resources);
    assert_eq!(decoded.recent_events, snapshot.recent_events);
    assert_eq!(decoded.json_export, None);
    assert!(decoded.entities.iter().any(|row| {
        row.entity_bits == node.to_bits() && row.name.as_deref() == Some("ExportNode")
    }));

    app.world_mut().write_message(ExportInspectJsonRequest);
    app.update();
    let reexported_snapshot = overlay_snapshot(&mut app);
    let reexported = reexported_snapshot
        .json_export
        .as_deref()
        .expect("re-exported json");
    let redecoded: InspectSnapshot = serde_json::from_str(reexported).expect("valid re-export");
    assert_eq!(redecoded.json_export, None);

    let expected = InspectSnapshotUpdated {
        revision: 1,
        entity_count,
    };
    let received_messages = &app.world().resource::<ReceivedMessages>().0;
    let observed_events = &app.world().resource::<ObservedEvents>().0;
    assert_eq!(received_messages, &[expected]);
    assert_eq!(observed_events, &[expected]);
}
