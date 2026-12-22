use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{Entity, MessageWriter, On, ResMut, Resource};
use vmux_window::file_drop::{
    FileDragCancelled, FileDragDropped, FileDragHovered, FileDragOutCompleted,
    FileDragOutDispatched, FileDropPosition, PendingFileDragOut, StartFileDragOutRequest,
    WindowFileDropPlugin, WindowFileHoverState,
};
use vmux_window::persistence::{
    DisplayWorkArea, LoadWindowStatesRequest, PersistedWindowGeometry, RecordWindowGeometryRequest,
    SaveWindowStatesRequest, WindowGeometryClamp, WindowGeometryError, WindowPersistenceKey,
    WindowStateIoFailed, WindowStatePlugin, WindowStateStore, WindowStatesLoaded,
    WindowStatesSaved,
};

fn wait_until(app: &mut App, mut check: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if check(app) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for ECS state");
        std::thread::yield_now();
    }
}

fn drain_messages<M: bevy_ecs::message::Message + Clone>(app: &mut App) -> Vec<M> {
    let mut messages = app.world_mut().resource_mut::<Messages<M>>();
    messages.drain().collect()
}

#[test]
fn geometry_clamping_enforces_minimums_rejects_zero_and_clamps_to_work_area() {
    let zero_width = WindowGeometryClamp {
        geometry: PersistedWindowGeometry {
            width: 0,
            height: 600,
            ..Default::default()
        },
        min_width: 320,
        min_height: 240,
        work_area: None,
    };
    assert_eq!(
        PersistedWindowGeometry::try_from(zero_width),
        Err(WindowGeometryError::ZeroWidth)
    );

    let zero_height = WindowGeometryClamp {
        geometry: PersistedWindowGeometry {
            width: 800,
            height: 0,
            ..Default::default()
        },
        min_width: 320,
        min_height: 240,
        work_area: None,
    };
    assert_eq!(
        PersistedWindowGeometry::try_from(zero_height),
        Err(WindowGeometryError::ZeroHeight)
    );

    let undersized = WindowGeometryClamp {
        geometry: PersistedWindowGeometry {
            x: 20,
            y: 40,
            width: 120,
            height: 80,
            maximized: false,
            fullscreen: false,
            display_id: Some("display-1".to_string()),
        },
        min_width: 320,
        min_height: 240,
        work_area: None,
    };
    let clamped = PersistedWindowGeometry::try_from(undersized).unwrap();
    assert_eq!(clamped.width, 320);
    assert_eq!(clamped.height, 240);
    assert_eq!(clamped.x, 20);
    assert_eq!(clamped.y, 40);

    let offscreen = WindowGeometryClamp {
        geometry: PersistedWindowGeometry {
            x: -500,
            y: 2500,
            width: 2000,
            height: 1500,
            maximized: true,
            fullscreen: false,
            display_id: Some("primary".to_string()),
        },
        min_width: 320,
        min_height: 240,
        work_area: Some(DisplayWorkArea {
            x: 100,
            y: 50,
            width: 1280,
            height: 720,
        }),
    };
    let clamped = PersistedWindowGeometry::try_from(offscreen).unwrap();
    assert_eq!(clamped.x, 100);
    assert_eq!(clamped.y, 50);
    assert_eq!(clamped.width, 1280);
    assert_eq!(clamped.height, 720);
    assert!(clamped.maximized);
}

#[test]
fn record_geometry_clamps_undersized_rejects_zero_and_syncs_keyed_window() {
    let mut app = App::new();
    app.add_plugins(WindowStatePlugin);
    app.world_mut().spawn(DisplayWorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    });
    let window = app
        .world_mut()
        .spawn(WindowPersistenceKey("main".to_string()))
        .id();

    app.world_mut().write_message(RecordWindowGeometryRequest {
        key: "main".to_string(),
        geometry: PersistedWindowGeometry {
            x: 10,
            y: 20,
            width: 0,
            height: 500,
            ..Default::default()
        },
    });
    app.update();
    assert!(!app.world().resource::<WindowStateStore>().dirty);
    assert!(
        app.world()
            .resource::<WindowStateStore>()
            .entries
            .is_empty()
    );
    assert!(app.world().get::<PersistedWindowGeometry>(window).is_none());

    app.world_mut().write_message(RecordWindowGeometryRequest {
        key: "main".to_string(),
        geometry: PersistedWindowGeometry {
            x: 2500,
            y: -100,
            width: 150,
            height: 100,
            maximized: false,
            fullscreen: false,
            display_id: Some("built-in".to_string()),
        },
    });
    app.update();

    let expected = PersistedWindowGeometry {
        x: 1600,
        y: 0,
        width: 320,
        height: 240,
        maximized: false,
        fullscreen: false,
        display_id: Some("built-in".to_string()),
    };
    let store = app.world().resource::<WindowStateStore>();
    assert!(store.dirty);
    assert_eq!(store.entries.get("main"), Some(&expected));
    assert_eq!(
        app.world().get::<PersistedWindowGeometry>(window),
        Some(&expected)
    );
}

#[test]
fn save_and_reload_round_trip_across_fresh_app() {
    let dir = tempfile::tempdir().unwrap();
    let state_path = dir.path().join("nested").join("windows.json");

    let main_geometry = PersistedWindowGeometry {
        x: 120,
        y: 80,
        width: 1440,
        height: 900,
        maximized: false,
        fullscreen: true,
        display_id: Some("display-main".to_string()),
    };
    let inspector_geometry = PersistedWindowGeometry {
        x: 40,
        y: 60,
        width: 640,
        height: 480,
        maximized: true,
        fullscreen: false,
        display_id: None,
    };

    let mut writer_app = App::new();
    writer_app.add_plugins(WindowStatePlugin);
    writer_app
        .world_mut()
        .resource_mut::<WindowStateStore>()
        .path = state_path.clone();
    writer_app
        .world_mut()
        .write_message(RecordWindowGeometryRequest {
            key: "main".to_string(),
            geometry: main_geometry.clone(),
        });
    writer_app
        .world_mut()
        .write_message(RecordWindowGeometryRequest {
            key: "inspector".to_string(),
            geometry: inspector_geometry.clone(),
        });
    writer_app
        .world_mut()
        .write_message(SaveWindowStatesRequest);

    let mut saved_events = Vec::new();
    wait_until(&mut writer_app, |app| {
        saved_events.extend(drain_messages::<WindowStatesSaved>(app));
        !saved_events.is_empty()
    });
    assert_eq!(saved_events, vec![WindowStatesSaved { count: 2 }]);
    assert!(!writer_app.world().resource::<WindowStateStore>().dirty);
    assert!(drain_messages::<WindowStateIoFailed>(&mut writer_app).is_empty());

    let mut reader_app = App::new();
    reader_app.add_plugins(WindowStatePlugin);
    reader_app
        .world_mut()
        .resource_mut::<WindowStateStore>()
        .path = state_path;
    let main_window = reader_app
        .world_mut()
        .spawn(WindowPersistenceKey("main".to_string()))
        .id();
    reader_app
        .world_mut()
        .write_message(LoadWindowStatesRequest);

    let mut loaded_events = Vec::new();
    wait_until(&mut reader_app, |app| {
        loaded_events.extend(drain_messages::<WindowStatesLoaded>(app));
        !loaded_events.is_empty()
    });
    assert_eq!(loaded_events, vec![WindowStatesLoaded { count: 2 }]);
    let store = reader_app.world().resource::<WindowStateStore>();
    assert!(!store.dirty);
    assert_eq!(store.entries.get("main"), Some(&main_geometry));
    assert_eq!(store.entries.get("inspector"), Some(&inspector_geometry));
    assert_eq!(
        reader_app
            .world()
            .get::<PersistedWindowGeometry>(main_window),
        Some(&main_geometry)
    );
}

#[test]
fn load_handles_missing_corrupt_json_and_zero_sized_entries() {
    let dir = tempfile::tempdir().unwrap();
    let missing_path = dir.path().join("does-not-exist.json");

    let mut app = App::new();
    app.add_plugins(WindowStatePlugin);
    app.world_mut().resource_mut::<WindowStateStore>().path = missing_path;
    app.world_mut().write_message(LoadWindowStatesRequest);

    let mut loaded = Vec::new();
    wait_until(&mut app, |app| {
        loaded.extend(drain_messages::<WindowStatesLoaded>(app));
        !loaded.is_empty()
    });
    assert_eq!(loaded, vec![WindowStatesLoaded { count: 0 }]);
    assert!(drain_messages::<WindowStateIoFailed>(&mut app).is_empty());

    let corrupt_path = dir.path().join("corrupt.json");
    std::fs::write(&corrupt_path, "{ invalid json").unwrap();
    app.world_mut().resource_mut::<WindowStateStore>().path = corrupt_path;
    app.world_mut().write_message(LoadWindowStatesRequest);

    let mut failures = Vec::new();
    wait_until(&mut app, |app| {
        failures.extend(drain_messages::<WindowStateIoFailed>(app));
        !failures.is_empty()
    });
    assert_eq!(failures.len(), 1);
    assert!(!failures[0].error.is_empty());

    let mixed_path = dir.path().join("mixed.json");
    std::fs::write(
        &mixed_path,
        r#"{
            "corrupt": { "x": 0, "y": 0, "width": 0, "height": 400, "maximized": false, "fullscreen": false, "display_id": null },
            "valid": { "x": 15, "y": 25, "width": 100, "height": 80, "maximized": false, "fullscreen": false, "display_id": null }
        }"#,
    )
    .unwrap();
    app.world_mut().resource_mut::<WindowStateStore>().path = mixed_path;
    app.world_mut().write_message(LoadWindowStatesRequest);

    loaded.clear();
    wait_until(&mut app, |app| {
        loaded.extend(drain_messages::<WindowStatesLoaded>(app));
        !loaded.is_empty()
    });
    assert_eq!(loaded, vec![WindowStatesLoaded { count: 1 }]);
    let store = app.world().resource::<WindowStateStore>();
    assert!(!store.entries.contains_key("corrupt"));
    assert_eq!(
        store.entries.get("valid"),
        Some(&PersistedWindowGeometry {
            x: 15,
            y: 25,
            width: 320,
            height: 240,
            maximized: false,
            fullscreen: false,
            display_id: None,
        })
    );
}

#[derive(Resource, Default)]
struct ObservedDrops(Vec<FileDragDropped>);

fn observe_drop(trigger: On<FileDragDropped>, mut observed: ResMut<ObservedDrops>) {
    observed.0.push(trigger.event().clone());
}

#[test]
fn file_drag_hover_update_drop_and_cancel_lifecycle() {
    let mut app = App::new();
    app.add_plugins(WindowFileDropPlugin)
        .init_resource::<ObservedDrops>()
        .add_observer(observe_drop);

    let win_a = app.world_mut().spawn_empty().id();
    let win_b = app.world_mut().spawn_empty().id();
    let file_one = PathBuf::from("/tmp/readme.md");
    let file_two = PathBuf::from("/tmp/image.png");

    app.world_mut().write_message(FileDragHovered {
        window: win_a,
        paths: vec![file_one.clone()],
        position: FileDropPosition { x: 12.0, y: 34.0 },
    });
    app.world_mut().write_message(FileDragHovered {
        window: win_b,
        paths: vec![file_two.clone()],
        position: FileDropPosition { x: 50.0, y: 60.0 },
    });
    app.update();

    assert_eq!(
        app.world().get::<WindowFileHoverState>(win_a),
        Some(&WindowFileHoverState {
            paths: vec![file_one.clone()],
            position: FileDropPosition { x: 12.0, y: 34.0 },
        })
    );
    assert_eq!(
        app.world().get::<WindowFileHoverState>(win_b),
        Some(&WindowFileHoverState {
            paths: vec![file_two.clone()],
            position: FileDropPosition { x: 50.0, y: 60.0 },
        })
    );

    app.world_mut().write_message(FileDragHovered {
        window: win_a,
        paths: vec![file_one.clone(), file_two.clone()],
        position: FileDropPosition { x: 88.5, y: 99.5 },
    });
    app.update();
    assert_eq!(
        app.world().get::<WindowFileHoverState>(win_a),
        Some(&WindowFileHoverState {
            paths: vec![file_one.clone(), file_two.clone()],
            position: FileDropPosition { x: 88.5, y: 99.5 },
        })
    );

    let dropped = FileDragDropped {
        window: win_a,
        paths: vec![file_one.clone(), file_two.clone()],
        position: FileDropPosition { x: 88.5, y: 99.5 },
    };
    app.world_mut().write_message(dropped.clone());
    app.update();

    assert!(app.world().get::<WindowFileHoverState>(win_a).is_none());
    assert!(app.world().get::<WindowFileHoverState>(win_b).is_some());
    assert_eq!(app.world().resource::<ObservedDrops>().0, vec![dropped]);

    app.world_mut()
        .write_message(FileDragCancelled { window: win_b });
    app.update();
    assert!(app.world().get::<WindowFileHoverState>(win_b).is_none());
    assert_eq!(app.world().resource::<ObservedDrops>().0.len(), 1);
}

#[derive(Resource, Default)]
struct RecordedDragOuts(Vec<(Entity, Vec<PathBuf>)>);

fn accept_drag_out(
    trigger: On<FileDragOutDispatched>,
    mut recorded: ResMut<RecordedDragOuts>,
    mut completed: MessageWriter<FileDragOutCompleted>,
) {
    let event = trigger.event();
    recorded.0.push((event.window, event.paths.clone()));
    completed.write(FileDragOutCompleted {
        window: event.window,
        accepted: true,
        error: None,
    });
}

#[test]
fn file_drag_out_validates_paths_dispatches_and_completes_via_observer_hook() {
    let mut app = App::new();
    app.add_plugins(WindowFileDropPlugin)
        .init_resource::<RecordedDragOuts>()
        .add_observer(accept_drag_out);

    let window = app.world_mut().spawn_empty().id();

    app.world_mut().write_message(StartFileDragOutRequest {
        window,
        paths: Vec::new(),
    });
    app.world_mut().write_message(StartFileDragOutRequest {
        window,
        paths: vec![PathBuf::new()],
    });
    app.update();

    let rejected = drain_messages::<FileDragOutCompleted>(&mut app);
    assert_eq!(rejected.len(), 2);
    assert!(
        rejected
            .iter()
            .all(|event| !event.accepted && event.error.is_some())
    );
    assert!(app.world().resource::<RecordedDragOuts>().0.is_empty());
    assert!(app.world().get::<PendingFileDragOut>(window).is_none());

    let export_paths = vec![PathBuf::from("/tmp/export.txt")];
    app.world_mut().write_message(StartFileDragOutRequest {
        window,
        paths: export_paths.clone(),
    });
    app.update();

    let completed = drain_messages::<FileDragOutCompleted>(&mut app);
    assert_eq!(
        completed,
        vec![FileDragOutCompleted {
            window,
            accepted: true,
            error: None,
        }]
    );
    assert_eq!(
        app.world().resource::<RecordedDragOuts>().0,
        vec![(window, export_paths)]
    );
    assert!(app.world().get::<PendingFileDragOut>(window).is_none());
}

#[test]
fn file_drag_out_tracks_pending_state_and_rejects_concurrent_drag_on_same_window() {
    let mut app = App::new();
    app.add_plugins(WindowFileDropPlugin);
    let window = app.world_mut().spawn_empty().id();
    let paths = vec![PathBuf::from("/tmp/doc.pdf")];

    app.world_mut().write_message(StartFileDragOutRequest {
        window,
        paths: paths.clone(),
    });
    app.update();

    assert_eq!(
        app.world().get::<PendingFileDragOut>(window),
        Some(&PendingFileDragOut {
            paths: paths.clone()
        })
    );
    let dispatched = drain_messages::<FileDragOutDispatched>(&mut app);
    assert_eq!(
        dispatched,
        vec![FileDragOutDispatched {
            window,
            paths: paths.clone(),
        }]
    );

    app.world_mut()
        .write_message(StartFileDragOutRequest { window, paths });
    app.update();
    let busy = drain_messages::<FileDragOutCompleted>(&mut app);
    assert_eq!(busy.len(), 1);
    assert!(!busy[0].accepted);
    assert!(busy[0].error.is_some());

    app.world_mut().write_message(FileDragOutCompleted {
        window,
        accepted: false,
        error: None,
    });
    app.update();
    assert!(app.world().get::<PendingFileDragOut>(window).is_none());
}
