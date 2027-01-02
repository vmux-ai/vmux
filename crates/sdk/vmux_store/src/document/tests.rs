use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit};
use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_time::{Clock, ClockAdvanced};

use super::*;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

fn drive_until_message<M: Message>(app: &mut App) -> Vec<M> {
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
        thread::sleep(Duration::from_millis(2));
    }
}

fn setup_app(config: DocumentStoreConfig<SampleDoc>) -> (App, Instant) {
    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(DocumentPlugin::<SampleDoc>::new(config))
        .insert_resource(Clock::from((start, 0)));
    (app, start)
}

fn doc(app: &App) -> &SampleDoc {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<SampleDoc>())
        .expect("SampleDoc")
}

fn doc_mut(app: &mut App) -> Mut<'_, SampleDoc> {
    let world = app.world_mut();
    world.query::<&mut SampleDoc>().single_mut(world).unwrap()
}

fn doc_state(app: &App) -> &DocumentStoreState<SampleDoc> {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<DocumentStoreState<SampleDoc>>())
        .expect("DocumentStoreState<SampleDoc>")
}

fn doc_config_mut(app: &mut App) -> Mut<'_, DocumentStoreConfig<SampleDoc>> {
    let world = app.world_mut();
    world
        .query::<&mut DocumentStoreConfig<SampleDoc>>()
        .single_mut(world)
        .unwrap()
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
    assert_eq!(*doc(&app), SampleDoc::default());
    assert_eq!(doc_state(&app).phase, DocumentStorePhase::Ready);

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
    fs::write(&ron_path, "(version: 1, title: \"initial\", count: 3)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(ron_path.clone()),
        format: DocumentFormat::Ron,
        debounce: Duration::from_millis(250),
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(doc(&app).title, "initial");
    assert_eq!(doc(&app).count, 3);

    doc_mut(&mut app).title = "updated".into();
    app.update();
    assert!(doc_state(&app).dirty);

    let _ = ClockAdvanced::from((
        &*app.world_mut().resource_mut::<Clock>(),
        Duration::from_millis(100),
    ));
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<DocumentSaved<SampleDoc>>>()
            .drain()
            .next()
            .is_none()
    );
    assert!(fs::read_to_string(&ron_path).unwrap().contains("initial"));

    let _ = ClockAdvanced::from((
        &*app.world_mut().resource_mut::<Clock>(),
        Duration::from_millis(200),
    ));
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].result, Ok(()));
    assert!(!saved[0].skipped);
    assert!(!doc_state(&app).dirty);

    let (mut reload_app, _) = setup_app(DocumentStoreConfig {
        path: Some(ron_path),
        format: DocumentFormat::Ron,
        ..Default::default()
    });
    let reloaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut reload_app);
    assert!(reloaded[0].existed);
    assert_eq!(doc(&reload_app).title, "updated");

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
    doc_mut(&mut json_app).title = "json-doc".into();
    let json_saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut json_app);
    assert_eq!(json_saved[0].result, Ok(()));
    assert!(!json_saved[0].skipped);
    assert_eq!(
        fs::read_to_string(&json_path).unwrap(),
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
    fs::write(&path, "(version: 1, name: \"legacy-title\")\n").unwrap();

    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(
        DocumentPlugin::<SampleDoc>::new(DocumentStoreConfig {
            path: Some(path.clone()),
            format: DocumentFormat::Ron,
            schema_version: Some(2),
            debounce: Duration::ZERO,
            ..Default::default()
        })
        .with_migration(migrate_v1_to_v2),
    )
    .insert_resource(Clock::from((start, 0)));

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].migrated_from, Some(1));
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(
        *doc(&app),
        SampleDoc {
            version: 2,
            title: "legacy-title".into(),
            count: 1,
        }
    );

    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let raw = fs::read_to_string(&path).unwrap();
    let persisted: SampleDoc = ron::from_str(&raw).unwrap();
    assert_eq!(persisted.version, 2);
    assert_eq!(persisted.title, "legacy-title");
}

#[test]
fn unsupported_version_without_migration_errors_when_recovery_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.json");
    fs::write(&path, r#"{"version":99,"title":"future","count":1}"#).unwrap();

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
    assert_eq!(doc_state(&app).phase, DocumentStorePhase::Failed);
    assert!(path.exists());
}

#[test]
fn corrupt_file_moves_to_timestamped_backup_and_recovers_to_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.ron");
    let garbage = "((not valid ron!!";
    fs::write(&path, garbage).unwrap();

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
        fs::read_to_string(&recovered[0].backup_path).unwrap(),
        garbage
    );
    assert!(!path.exists());
    assert_eq!(*doc(&app), SampleDoc::default());
    assert_eq!(doc_state(&app).phase, DocumentStorePhase::Ready);

    doc_mut(&mut app).title = "healed".into();
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let healed: SampleDoc = ron::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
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

    doc_mut(&mut app).title = "flushed-now".into();
    app.world_mut()
        .write_message(DocumentFlushRequest::<SampleDoc>::default());
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let disk: SampleDoc = ron::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(disk.title, "flushed-now");

    doc_mut(&mut app).title = "flushed-on-exit".into();
    app.update();
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let disk_after_exit: SampleDoc = ron::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(disk_after_exit.title, "flushed-on-exit");
}

#[test]
fn dynamic_path_switch_flushes_dirty_previous_file_and_loads_next() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("space-a.ron");
    let path_b = dir.path().join("space-b.ron");
    fs::write(&path_b, "(version: 1, title: \"from-b\", count: 7)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path_a.clone()),
        debounce: Duration::from_secs(60),
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);

    doc_mut(&mut app).title = "from-a".into();
    doc_config_mut(&mut app).path = Some(path_b.clone());

    let loaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(loaded[0].path, path_b);
    assert_eq!(doc(&app).title, "from-b");
    let saved = drive_until_message::<DocumentSaved<SampleDoc>>(&mut app);
    assert_eq!(saved[0].path, path_a);
    assert_eq!(saved[0].result, Ok(()));
    let disk_a: SampleDoc = ron::from_str(&fs::read_to_string(&path_a).unwrap()).unwrap();
    assert_eq!(disk_a.title, "from-a");
}

#[test]
fn reload_request_refreshes_from_disk_and_oversized_file_errors_without_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reload.ron");
    fs::write(&path, "(version: 1, title: \"v1\", count: 1)\n").unwrap();

    let (mut app, _) = setup_app(DocumentStoreConfig {
        path: Some(path.clone()),
        max_bytes: 128,
        ..Default::default()
    });
    let _ = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(doc(&app).title, "v1");

    fs::write(&path, "(version: 1, title: \"v2\", count: 2)\n").unwrap();
    app.world_mut()
        .write_message(DocumentReloadRequest::<SampleDoc>::default());
    let reloaded = drive_until_message::<DocumentLoaded<SampleDoc>>(&mut app);
    assert_eq!(reloaded[0].result, Ok(()));
    assert_eq!(doc(&app).title, "v2");

    fs::write(&path, vec![b'x'; 256]).unwrap();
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

#[derive(Resource, Default)]
struct StageTrace(Vec<&'static str>);

fn record_stage(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
    move |mut trace: ResMut<StageTrace>| {
        trace.0.push(label);
    }
}

#[test]
fn document_store_sets_anchor_into_io_and_reconcile_phases() {
    let mut app = App::new();
    app.add_plugins((
        vmux_time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
        DocumentPlugin::<SampleDoc>::default(),
    ))
    .init_resource::<StageTrace>()
    .add_systems(
        PostUpdate,
        record_stage("project").in_set(vmux_ecs::FrameSet::Project),
    )
    .add_systems(
        Update,
        record_stage("doc_dispatch").in_set(DocumentStoreSet::Dispatch),
    )
    .add_systems(
        Update,
        record_stage("doc_sync").in_set(DocumentStoreSet::Sync),
    )
    .add_systems(
        Update,
        record_stage("reconcile_persist")
            .in_set(vmux_ecs::FrameSet::Reconcile)
            .before(DocumentStoreSet::Sync),
    )
    .add_systems(
        Update,
        record_stage("doc_collect").in_set(DocumentStoreSet::Collect),
    )
    .add_systems(
        Update,
        record_stage("sync").in_set(vmux_ecs::FrameSet::Sync),
    );

    app.update();

    let trace = &app.world().resource::<StageTrace>().0;
    let pos = |label: &str| {
        trace
            .iter()
            .position(|item| *item == label)
            .unwrap_or_else(|| panic!("missing stage {label}"))
    };
    assert!(pos("sync") < pos("doc_collect"));
    assert!(pos("doc_collect") < pos("reconcile_persist"));
    assert!(pos("reconcile_persist") < pos("doc_sync"));
    assert!(pos("doc_sync") < pos("doc_dispatch"));
    assert!(pos("doc_dispatch") < pos("project"));
}
