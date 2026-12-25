use std::time::{Duration, Instant};

use bevy_app::{App, AppExit};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};
use vmux_time::Clock;

use super::*;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SampleDoc {
    version: u32,
    title: String,
    count: u32,
}

#[derive(Deserialize)]
struct SampleDocV1 {
    name: String,
}

fn migrate_v1_to_v2(version: u32, raw: &str) -> Result<SampleDoc, String> {
    if version != 1 {
        return Err(format!("unexpected legacy version {version}"));
    }
    let legacy: SampleDocV1 = ron::from_str(raw).map_err(|error| error.to_string())?;
    Ok(SampleDoc {
        version: 2,
        title: legacy.name,
        count: 1,
    })
}

fn drive_until_message<M: bevy_ecs::message::Message>(app: &mut App) -> Vec<M> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let items: Vec<M> = app
            .world_mut()
            .resource_mut::<Messages<M>>()
            .drain()
            .collect();
        if !items.is_empty() {
            return items;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for document message"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn setup_app(config: DocumentStoreConfig<SampleDoc>) -> (App, Instant) {
    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(DocumentStorePlugin::<SampleDoc>::default())
        .insert_resource(Clock::fake_at(start, 0))
        .insert_resource(config);
    (app, start)
}

#[test]
fn missing_file_loads_default_without_creating_file_or_spurious_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.ron");
    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        debounce: Duration::ZERO,
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].path, path);
    assert!(!loaded[0].existed);
    assert_eq!(loaded[0].migrated_from, None);
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(*app.world().resource::<SampleDoc>(), SampleDoc::default());
    assert_eq!(
        app.world()
            .resource::<DocumentStoreState<SampleDoc>>()
            .phase,
        DocumentStorePhase::Ready
    );

    app.update();
    app.update();
    assert!(!path.exists());
    assert!(
        app.world_mut()
            .resource_mut::<Messages<DocumentSaved<SampleDoc>>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn initial_load_and_debounced_autosave_roundtrip_for_ron_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let ron_path = dir.path().join("doc.ron");
    std::fs::write(&ron_path, "(version: 1, title: \"initial\", count: 3)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(ron_path.clone()),
        format: DocumentFormat::Ron,
        debounce: Duration::from_millis(250),
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(app.world().resource::<SampleDoc>().title, "initial");
    assert_eq!(app.world().resource::<SampleDoc>().count, 3);

    app.world_mut().resource_mut::<SampleDoc>().title = "updated".into();
    app.update();
    assert!(
        app.world()
            .resource::<DocumentStoreState<SampleDoc>>()
            .dirty
    );

    app.world_mut()
        .resource_mut::<Clock>()
        .advance(Duration::from_millis(100));
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<DocumentSaved<SampleDoc>>>()
            .drain()
            .next()
            .is_none()
    );
    assert!(
        std::fs::read_to_string(&ron_path)
            .unwrap()
            .contains("initial")
    );

    app.world_mut()
        .resource_mut::<Clock>()
        .advance(Duration::from_millis(200));
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].result, Ok(()));
    assert!(!saved[0].skipped);
    assert!(
        !app.world()
            .resource::<DocumentStoreState<SampleDoc>>()
            .dirty
    );

    let (mut reload_app, _) = setup_app(DocumentStoreConfig {
        path: Some(ron_path),
        format: DocumentFormat::Ron,
        ..Default::default()
    });
    let reloaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut reload_app);
    assert!(reloaded[0].existed);
    assert_eq!(reload_app.world().resource::<SampleDoc>().title, "updated");

    let json_path = dir.path().join("nested").join("doc.json");
    let (mut json_app, _) = setup_app(DocumentStoreConfig {
        path: Some(json_path.clone()),
        format: DocumentFormat::Json,
        pretty: false,
        trailing_newline: false,
        debounce: Duration::ZERO,
        skip_unchanged_writes: true,
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut json_app);
    json_app.world_mut().resource_mut::<SampleDoc>().title = "json-doc".into();
    let json_saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut json_app);
    assert_eq!(json_saved[0].result, Ok(()));
    assert!(!json_saved[0].skipped);
    assert_eq!(
        std::fs::read_to_string(&json_path).unwrap(),
        r#"{"version":0,"title":"json-doc","count":0}"#
    );

    json_app
        .world_mut()
        .write_message(DocumentFlushRequest::<SampleDoc>::default());
    let skipped = drive_until_message::<DocumentSaved<SampleDoc>>(&mut json_app);
    assert_eq!(skipped[0].result, Ok(()));
    assert!(skipped[0].skipped);
}

#[test]
fn schema_version_migration_upgrades_legacy_document_and_autosaves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("migrated.ron");
    std::fs::write(&path, "(version: 1, name: \"legacy-title\")\n").unwrap();

    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(DocumentStorePlugin::<SampleDoc>::with_migration(
        migrate_v1_to_v2,
    ))
    .insert_resource(Clock::fake_at(start, 0))
    .insert_resource(DocumentStoreConfig::<SampleDoc> {
        path: Some(path.clone()),
        format: DocumentFormat::Ron,
        schema_version: Some(2),
        debounce: Duration::ZERO,
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].migrated_from, Some(1));
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(
        *app.world().resource::<SampleDoc>(),
        SampleDoc {
            version: 2,
            title: "legacy-title".into(),
            count: 1,
        }
    );

    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let raw = std::fs::read_to_string(&path).unwrap();
    let persisted: SampleDoc = ron::from_str(&raw).unwrap();
    assert_eq!(persisted.version, 2);
    assert_eq!(persisted.title, "legacy-title");
}

#[test]
fn unsupported_version_without_migration_errors_when_recovery_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.json");
    std::fs::write(&path, r#"{"version":99,"title":"future","count":1}"#).unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        format: DocumentFormat::Json,
        schema_version: Some(1),
        recover_corrupt: false,
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(
        loaded[0].result,
        Err(DocumentStoreError::UnsupportedVersion {
            found: 99,
            expected: 1,
        })
    );
    assert_eq!(
        app.world()
            .resource::<DocumentStoreState<SampleDoc>>()
            .phase,
        DocumentStorePhase::Failed
    );
    assert!(path.exists());
}

#[test]
fn corrupt_file_moves_to_timestamped_backup_and_recovers_to_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.ron");
    let garbage = "((not valid ron!!";
    std::fs::write(&path, garbage).unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        recover_corrupt: true,
        ..Default::default()
    });

    let recovered = drive_until_message::<DocumentRecovered<SampleDoc>>(&mut app);
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].path, path);
    let backup_name = recovered[0]
        .backup_path
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert!(backup_name.starts_with("broken.ron.corrupt."));
    assert!(backup_name.ends_with(".bak"));
    assert_eq!(
        std::fs::read_to_string(&recovered[0].backup_path).unwrap(),
        garbage
    );
    assert!(!path.exists());
    assert_eq!(*app.world().resource::<SampleDoc>(), SampleDoc::default());
    assert_eq!(
        app.world()
            .resource::<DocumentStoreState<SampleDoc>>()
            .phase,
        DocumentStorePhase::Ready
    );

    app.world_mut().resource_mut::<SampleDoc>().title = "healed".into();
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let healed: SampleDoc = ron::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(healed.title, "healed");
}

#[test]
fn flush_request_bypasses_debounce_and_app_exit_flushes_synchronously() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flush.ron");
    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        debounce: Duration::from_secs(300),
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);

    app.world_mut().resource_mut::<SampleDoc>().title = "flushed-now".into();
    app.world_mut()
        .write_message(DocumentFlushRequest::<SampleDoc>::default());
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let disk: SampleDoc = ron::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(disk.title, "flushed-now");

    app.world_mut().resource_mut::<SampleDoc>().title = "flushed-on-exit".into();
    app.update();
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let disk_after_exit: SampleDoc =
        ron::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(disk_after_exit.title, "flushed-on-exit");
}

#[test]
fn dynamic_path_switch_flushes_dirty_previous_file_and_loads_next() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("space-a.ron");
    let path_b = dir.path().join("space-b.ron");
    std::fs::write(&path_b, "(version: 1, title: \"from-b\", count: 7)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path_a.clone()),
        debounce: Duration::from_secs(60),
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);

    app.world_mut().resource_mut::<SampleDoc>().title = "from-a".into();
    app.world_mut()
        .resource_mut::<DocumentStoreConfig<SampleDoc>>()
        .path = Some(path_b.clone());

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(loaded[0].path, path_b);
    assert_eq!(app.world().resource::<SampleDoc>().title, "from-b");
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].path, path_a);
    assert_eq!(saved[0].result, Ok(()));
    let disk_a: SampleDoc = ron::from_str(&std::fs::read_to_string(&path_a).unwrap()).unwrap();
    assert_eq!(disk_a.title, "from-a");
}

#[test]
fn reload_request_refreshes_from_disk_and_oversized_file_errors_without_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reload.ron");
    std::fs::write(&path, "(version: 1, title: \"v1\", count: 1)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        max_bytes: 128,
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(app.world().resource::<SampleDoc>().title, "v1");

    std::fs::write(&path, "(version: 1, title: \"v2\", count: 2)\n").unwrap();
    app.world_mut()
        .write_message(DocumentReloadRequest::<SampleDoc>::default());
    let reloaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(reloaded[0].result, Ok(()));
    assert_eq!(app.world().resource::<SampleDoc>().title, "v2");

    std::fs::write(&path, vec![b'x'; 256]).unwrap();
    app.world_mut()
        .write_message(DocumentReloadRequest::<SampleDoc>::default());
    let failed = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert!(matches!(failed[0].result, Err(DocumentStoreError::Io(_))));
    assert!(path.exists());
    assert!(
        app.world_mut()
            .resource_mut::<Messages<DocumentRecovered<SampleDoc>>>()
            .drain()
            .next()
            .is_none()
    );
}
