use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_store::{
    RonDocument, RonDocumentDirty, RonDocumentError, RonDocumentPath, RonDocumentPlugin,
    RonDocumentSet, RonDocumentStatus,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct WorkspacePrefs {
    theme: String,
    zoom_percent: u32,
    pinned: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SecondaryDoc {
    label: String,
}

#[test]
fn loads_missing_then_saves_atomically_and_reloads_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("prefs.ron");

    let mut app = App::new();
    app.add_plugins((
        RonDocumentPlugin::<WorkspacePrefs>::default(),
        RonDocumentPlugin::<WorkspacePrefs>::default(),
    ));

    let entity = app
        .world_mut()
        .spawn((
            RonDocumentPath::from(path.clone()),
            RonDocument::<WorkspacePrefs>::default(),
        ))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity),
        Some(&RonDocumentStatus::Loaded { existed: false })
    );
    assert!(!path.exists());

    {
        let mut doc = app
            .world_mut()
            .get_mut::<RonDocument<WorkspacePrefs>>(entity)
            .unwrap();
        doc.0.theme = "frosted-light".into();
        doc.0.zoom_percent = 110;
        doc.0.pinned.insert("inbox".into(), true);
    }
    app.world_mut()
        .entity_mut(entity)
        .insert(RonDocumentDirty::<WorkspacePrefs>::default());

    app.update();
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity),
        Some(&RonDocumentStatus::Saved)
    );
    assert!(
        app.world()
            .get::<RonDocumentDirty<WorkspacePrefs>>(entity)
            .is_none()
    );
    assert!(path.is_file());

    let mut reloaded = App::new();
    reloaded.add_plugins(RonDocumentPlugin::<WorkspacePrefs>::default());
    let reloaded_entity = reloaded
        .world_mut()
        .spawn((
            RonDocumentPath::from(path.as_path()),
            RonDocument::<WorkspacePrefs>::default(),
        ))
        .id();

    reloaded.update();
    assert_eq!(
        reloaded.world().get::<RonDocumentStatus>(reloaded_entity),
        Some(&RonDocumentStatus::Loaded { existed: true })
    );
    let doc = reloaded
        .world()
        .get::<RonDocument<WorkspacePrefs>>(reloaded_entity)
        .unwrap();
    assert_eq!(doc.0.theme, "frosted-light");
    assert_eq!(doc.0.zoom_percent, 110);
    assert_eq!(doc.0.pinned.get("inbox"), Some(&true));
}

#[test]
fn corrupt_ron_and_size_limit_report_structured_failures() {
    let dir = tempfile::tempdir().unwrap();
    let corrupt_path = dir.path().join("corrupt.ron");
    fs::write(&corrupt_path, "not valid (( ron").unwrap();

    let mut app = App::new();
    app.add_plugins(RonDocumentPlugin::<WorkspacePrefs>::default().with_max_bytes(16));

    let corrupt_entity = app
        .world_mut()
        .spawn((
            RonDocumentPath(corrupt_path),
            RonDocument::<WorkspacePrefs>::default(),
        ))
        .id();

    app.update();
    assert!(matches!(
        app.world().get::<RonDocumentStatus>(corrupt_entity),
        Some(RonDocumentStatus::Failed(RonDocumentError::Decode(_)))
    ));

    let large_path = dir.path().join("large.ron");
    let large_entity = app
        .world_mut()
        .spawn((
            RonDocumentPath(large_path.clone()),
            RonDocument(WorkspacePrefs {
                theme: "a-very-long-theme-identifier-exceeding-limit".into(),
                zoom_percent: 100,
                pinned: BTreeMap::new(),
            }),
            RonDocumentDirty::<WorkspacePrefs>::default(),
        ))
        .id();

    app.update();
    assert!(matches!(
        app.world().get::<RonDocumentStatus>(large_entity),
        Some(RonDocumentStatus::Failed(RonDocumentError::TooLarge {
            max_bytes: 16,
            ..
        }))
    ));
    assert!(
        app.world()
            .get::<RonDocumentDirty<WorkspacePrefs>>(large_entity)
            .is_none()
    );
    assert!(!large_path.exists());
}

#[test]
fn changing_path_reloads_and_distinct_document_types_stay_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("a.ron");
    let path_b = dir.path().join("b.ron");
    let other_path = dir.path().join("other.ron");

    let mut app = App::new();
    app.add_plugins((
        RonDocumentPlugin::<WorkspacePrefs>::default(),
        RonDocumentPlugin::<SecondaryDoc>::default(),
    ));

    let entity_a = app
        .world_mut()
        .spawn((
            RonDocumentPath(path_a.clone()),
            RonDocument(WorkspacePrefs {
                theme: "alpha".into(),
                zoom_percent: 90,
                pinned: BTreeMap::new(),
            }),
            RonDocumentDirty::<WorkspacePrefs>::default(),
        ))
        .id();
    let entity_other = app
        .world_mut()
        .spawn((
            RonDocumentPath(other_path.clone()),
            RonDocument(SecondaryDoc {
                label: "sidecar".into(),
            }),
            RonDocumentDirty::<SecondaryDoc>::default(),
        ))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity_a),
        Some(&RonDocumentStatus::Saved)
    );
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity_other),
        Some(&RonDocumentStatus::Saved)
    );

    app.world_mut()
        .get_mut::<RonDocumentPath>(entity_a)
        .unwrap()
        .0 = path_b;
    app.update();
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity_a),
        Some(&RonDocumentStatus::Loaded { existed: false })
    );
    assert_eq!(
        app.world()
            .get::<RonDocument<WorkspacePrefs>>(entity_a)
            .unwrap()
            .0,
        WorkspacePrefs::default()
    );

    app.world_mut()
        .get_mut::<RonDocumentPath>(entity_a)
        .unwrap()
        .0 = path_a;
    app.update();
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity_a),
        Some(&RonDocumentStatus::Loaded { existed: true })
    );
    assert_eq!(
        app.world()
            .get::<RonDocument<WorkspacePrefs>>(entity_a)
            .unwrap()
            .0
            .theme,
        "alpha"
    );
}

#[test]
fn load_runs_before_user_update_and_save_persists_in_same_frame() {
    #[derive(Resource, Default)]
    struct SawLoaded(bool);

    fn mutate_after_load(
        mut docs: Query<(Entity, &mut RonDocument<WorkspacePrefs>, &RonDocumentStatus)>,
        mut saw: ResMut<SawLoaded>,
        mut commands: Commands,
    ) {
        for (entity, mut doc, status) in &mut docs {
            if matches!(status, RonDocumentStatus::Loaded { .. }) && !saw.0 {
                saw.0 = true;
                doc.0.zoom_percent = 125;
                commands
                    .entity(entity)
                    .insert(RonDocumentDirty::<WorkspacePrefs>::default());
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same-frame.ron");

    let mut app = App::new();
    app.add_plugins(RonDocumentPlugin::<WorkspacePrefs>::default())
        .init_resource::<SawLoaded>()
        .add_systems(Update, mutate_after_load.after(RonDocumentSet::Load));

    let entity = app
        .world_mut()
        .spawn((
            RonDocumentPath(PathBuf::from(&path)),
            RonDocument::<WorkspacePrefs>::default(),
        ))
        .id();

    app.update();
    assert!(app.world().resource::<SawLoaded>().0);
    assert_eq!(
        app.world().get::<RonDocumentStatus>(entity),
        Some(&RonDocumentStatus::Saved)
    );
    let raw = fs::read_to_string(&path).unwrap();
    let parsed: WorkspacePrefs = ron::from_str(&raw).unwrap();
    assert_eq!(parsed.zoom_percent, 125);
}
