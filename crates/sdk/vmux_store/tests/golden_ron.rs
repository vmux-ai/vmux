use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_reflect::Reflect;
use bevy_world_serialization::DynamicWorldBuilder;
use ron::ser::{PrettyConfig, to_string_pretty};
use serde::{Deserialize, Serialize};
use tempfile::tempdir;
use vmux_path::AtomicFile;
use vmux_store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentRecovered,
    DocumentSaved, DocumentStoreConfig, DocumentStoreError, DocumentStorePhase, DocumentStoreSet,
    DocumentStoreState, FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult,
    FileStoreCodec, FileStoreError, FileStorePlugin, PageViewPrefs, PageViewPrefsPlugin,
    RestoreValidator, RestoreValidatorOps, Save, SchemaPlugin, StorePath, StoreScope, StoreTicket,
    StoreTicketClock, Types, ViewDensity, ViewPreference,
};
use vmux_time::Clock;

const VIEW_PREFS_V1_RON: &str = include_str!("fixtures/view_prefs_v1.ron");
const WORKSPACE_V1_RON: &str = include_str!("fixtures/workspace_snapshot_v1.ron");
const WORKSPACE_V1_MINIMAL_RON: &str = include_str!("fixtures/workspace_snapshot_v1_minimal.ron");
const WORKSPACE_CORRUPT_RON: &str = include_str!("fixtures/workspace_snapshot_corrupt.ron");
const WORKSPACE_TRUNCATED_RON: &str = include_str!("fixtures/workspace_snapshot_truncated.ron");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
enum PaneKind {
    #[default]
    Terminal,
    Editor,
    Browser,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct PaneEntry {
    pane_id: String,
    title: String,
    kind: PaneKind,
    order: u32,
    #[serde(default)]
    pinned: bool,
}

fn default_zoom_percent() -> u16 {
    100
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct LayoutFlags {
    #[serde(default = "default_true")]
    show_sidebar: bool,
    #[serde(default)]
    compact_tabs: bool,
}

impl Default for LayoutFlags {
    fn default() -> Self {
        Self {
            show_sidebar: true,
            compact_tabs: false,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WorkspaceDocument {
    version: u32,
    workspace_id: String,
    title: String,
    #[serde(default)]
    panes: Vec<PaneEntry>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    active_pane: Option<String>,
    #[serde(default = "default_zoom_percent")]
    zoom_percent: u16,
    #[serde(default)]
    metadata: BTreeMap<String, String>,
    #[serde(default)]
    layout_flags: LayoutFlags,
}

impl Default for WorkspaceDocument {
    fn default() -> Self {
        Self {
            version: 1,
            workspace_id: String::new(),
            title: String::new(),
            panes: Vec::new(),
            tags: Vec::new(),
            pinned: false,
            active_pane: None,
            zoom_percent: default_zoom_percent(),
            metadata: BTreeMap::new(),
            layout_flags: LayoutFlags::default(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WorkspaceDocumentV2 {
    version: u32,
    workspace_id: String,
    title: String,
    panes: Vec<PaneEntry>,
    tags: Vec<String>,
    layout_mode: String,
}

impl Default for WorkspaceDocumentV2 {
    fn default() -> Self {
        Self {
            version: 2,
            workspace_id: String::new(),
            title: String::new(),
            panes: Vec::new(),
            tags: Vec::new(),
            layout_mode: "tiled".into(),
        }
    }
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct WorkspaceRoot;

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
struct PaneKey(String);

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
struct PaneSpec {
    title: String,
    kind: PaneKind,
    order: u32,
    pinned: bool,
}

#[vmux_store::store(WorkspaceRoot, PaneKey, PaneSpec, PaneKind, ChildOf)]
struct GoldenWorkspaceSchema;

struct RonWorkspaceCodec;

impl FileStoreCodec for RonWorkspaceCodec {
    type Snapshot = WorkspaceDocument;

    fn read(path: &Path) -> Result<Self::Snapshot, FileStoreError> {
        let body = fs::read_to_string(path).map_err(FileStoreError::from)?;
        ron::from_str::<WorkspaceDocument>(&body)
            .map_err(|error| FileStoreError::Io(format!("ron decode failed: {error}")))
    }

    fn write(path: &Path, snapshot: &Self::Snapshot) -> Result<(), FileStoreError> {
        let encoded = to_string_pretty(snapshot, PrettyConfig::new())
            .map_err(|error| FileStoreError::Io(format!("ron encode failed: {error}")))?;
        AtomicFile::write(path, encoded.as_bytes()).map_err(FileStoreError::from)
    }
}

fn migrate_workspace_v1_to_v2(version: u32, raw: &str) -> Result<WorkspaceDocumentV2, String> {
    if version != 1 {
        return Err(format!("unsupported workspace version {version}"));
    }
    let legacy: WorkspaceDocument = ron::from_str(raw).map_err(|error| error.to_string())?;
    Ok(WorkspaceDocumentV2 {
        version: 2,
        workspace_id: legacy.workspace_id,
        title: legacy.title,
        panes: legacy.panes,
        tags: legacy.tags,
        layout_mode: "tiled".into(),
    })
}

fn hydrate_workspace_entities(
    mut loaded: MessageReader<DocumentLoaded<WorkspaceDocument>>,
    docs: Query<(Entity, &WorkspaceDocument)>,
    existing_panes: Query<Entity, With<PaneKey>>,
    mut commands: Commands,
) {
    let mut ready = false;
    for event in loaded.read() {
        if event.result.is_ok() {
            ready = true;
        }
    }
    if !ready {
        return;
    }
    for entity in &existing_panes {
        commands.entity(entity).despawn();
    }
    let Ok((doc_entity, doc)) = docs.single() else {
        return;
    };
    commands.entity(doc_entity).insert((WorkspaceRoot, Save));
    for pane in &doc.panes {
        commands.spawn((
            ChildOf(doc_entity),
            Name::new(pane.title.clone()),
            PaneKey(pane.pane_id.clone()),
            PaneSpec {
                title: pane.title.clone(),
                kind: pane.kind,
                order: pane.order,
                pinned: pane.pinned,
            },
            Save,
        ));
    }
}

fn drive_until_message<M: Message>(app: &mut App) -> Vec<M> {
    let deadline = Instant::now() + Duration::from_secs(5);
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
            "timed out waiting for store message"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn setup_workspace_app(config: DocumentStoreConfig<WorkspaceDocument>) -> App {
    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins((
        SchemaPlugin::<GoldenWorkspaceSchema>::default(),
        DocumentPlugin::<WorkspaceDocument>::new(config),
    ))
    .add_systems(
        Update,
        hydrate_workspace_entities.after(DocumentStoreSet::Collect),
    )
    .insert_resource(Clock::fake_at(start, 0));
    app
}

fn setup_view_prefs_app(path: PathBuf) -> App {
    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(PageViewPrefsPlugin)
        .insert_resource(Clock::fake_at(start, 0));
    let world = app.world_mut();
    *world
        .query::<&mut DocumentStoreConfig<PageViewPrefs>>()
        .single_mut(world)
        .expect("PageViewPrefs config") = DocumentStoreConfig::<PageViewPrefs> {
        path: Some(path),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        periodic: None,
        ..Default::default()
    };
    app
}

fn read_doc<T: Component>(app: &App) -> &T {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<T>())
        .expect("document component")
}

fn read_state<T: Send + Sync + 'static>(app: &App) -> &DocumentStoreState<T> {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<DocumentStoreState<T>>())
        .expect("document store state")
}

fn collect_panes(app: &mut App) -> Vec<(String, PaneSpec)> {
    let world = app.world_mut();
    let mut panes: Vec<(String, PaneSpec)> = world
        .query::<(&PaneKey, &PaneSpec)>()
        .iter(world)
        .map(|(key, spec)| (key.0.clone(), spec.clone()))
        .collect();
    panes.sort_by_key(|(_, spec)| spec.order);
    panes
}

fn spawn_file_owner(app: &mut App, path: PathBuf) -> StoreTicket {
    let entity = app.world_mut().spawn(StorePath::new(path.clone())).id();
    let ticket = {
        let mut clock = app.world_mut().resource_mut::<StoreTicketClock>();
        StoreTicket::from((&mut *clock, entity, path))
    };
    app.world_mut()
        .entity_mut(entity)
        .insert(StoreScope(ticket.clone()));
    ticket
}

#[test]
fn frozen_v1_view_prefs_ron_deserializes_into_ecs_and_round_trips_losslessly() {
    let temp = tempdir().expect("tempdir");
    let path = temp.path().join("view_prefs_v1.ron");
    fs::write(&path, VIEW_PREFS_V1_RON).expect("write fixture");

    let mut app = setup_view_prefs_app(path.clone());
    let loaded = drive_until_message::<DocumentLoaded<PageViewPrefs>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));
    assert_eq!(
        read_state::<PageViewPrefs>(&app).phase,
        DocumentStorePhase::Ready
    );

    let expected = PageViewPrefs {
        views: BTreeMap::from([
            (
                "knowledge".into(),
                ViewPreference {
                    sort_field: Some("updated_at".into()),
                    sort_descending: true,
                    density: ViewDensity::Spacious,
                    hidden_columns: BTreeSet::from(["archive_reason".into()]),
                    split_ratio: Some(0.35),
                    active_filter: Some("tag:architecture".into()),
                },
            ),
            (
                "tasks".into(),
                ViewPreference {
                    sort_field: Some("priority".into()),
                    sort_descending: false,
                    density: ViewDensity::Compact,
                    hidden_columns: BTreeSet::from(["cycle".into(), "estimate".into()]),
                    split_ratio: Some(0.5),
                    active_filter: None,
                },
            ),
        ]),
    };
    assert_eq!(*read_doc::<PageViewPrefs>(&app), expected);

    app.world_mut()
        .write_message(DocumentFlushRequest::<PageViewPrefs>::default());
    let saved = drive_until_message::<DocumentSaved<PageViewPrefs>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].result, Ok(()));

    let mut reloaded = setup_view_prefs_app(path);
    let reload_events = drive_until_message::<DocumentLoaded<PageViewPrefs>>(&mut reloaded);
    assert_eq!(reload_events.len(), 1);
    assert!(reload_events[0].existed);
    assert_eq!(reload_events[0].result, Ok(()));
    assert_eq!(*read_doc::<PageViewPrefs>(&reloaded), expected);
}

#[test]
fn frozen_v1_workspace_ron_hydrates_canonical_ecs_entities_and_round_trips_losslessly() {
    let temp = tempdir().expect("tempdir");
    let path = temp.path().join("workspace_v1.ron");
    fs::write(&path, WORKSPACE_V1_RON).expect("write v1 fixture");

    let mut app = setup_workspace_app(DocumentStoreConfig {
        path: Some(path.clone()),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        periodic: None,
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<WorkspaceDocument>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));
    app.update();

    let loaded_doc = read_doc::<WorkspaceDocument>(&app).clone();
    assert_eq!(loaded_doc.version, 1);
    assert_eq!(loaded_doc.workspace_id, "ws-golden-v1");
    assert_eq!(loaded_doc.title, "Core Platform Workspace");
    assert_eq!(loaded_doc.tags, vec!["golden", "persistence", "v1"]);
    assert_eq!(loaded_doc.zoom_percent, 100);
    assert_eq!(loaded_doc.layout_flags, LayoutFlags::default());

    let panes = collect_panes(&mut app);
    assert_eq!(panes.len(), 3);
    assert_eq!(panes[0].0, "pane-terminal-1");
    assert_eq!(panes[0].1.kind, PaneKind::Terminal);
    assert!(panes[0].1.pinned);
    assert_eq!(panes[1].0, "pane-editor-2");
    assert_eq!(panes[1].1.kind, PaneKind::Editor);
    assert_eq!(panes[2].0, "pane-browser-3");
    assert_eq!(panes[2].1.kind, PaneKind::Browser);

    let filter = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<Types<GoldenWorkspaceSchema>>())
        .expect("schema types")
        .filter
        .clone();
    let entities: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<Save>>()
        .iter(app.world())
        .collect();
    assert_eq!(entities.len(), 4);

    let registry = app.world().resource::<AppTypeRegistry>().read();
    let snapshot = DynamicWorldBuilder::from_world(app.world(), &registry)
        .with_component_filter(filter)
        .extract_entities(entities.into_iter())
        .build();
    assert!(
        RestoreValidatorOps(RestoreValidator::ownership::<WorkspaceRoot>())
            .validate(&snapshot, &registry)
            .is_ok()
    );
    assert!(
        RestoreValidatorOps(RestoreValidator::unique::<PaneKey>("PaneKey"))
            .validate(&snapshot, &registry)
            .is_ok()
    );
    let world_ron = snapshot.serialize(&registry).expect("serialize world ron");
    assert!(world_ron.contains("pane-terminal-1"));
    assert!(world_ron.contains("pane-editor-2"));
    assert!(world_ron.contains("pane-browser-3"));
    drop(registry);

    app.world_mut()
        .write_message(DocumentFlushRequest::<WorkspaceDocument>::default());
    let saved = drive_until_message::<DocumentSaved<WorkspaceDocument>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));

    let mut reloaded = setup_workspace_app(DocumentStoreConfig {
        path: Some(path),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        periodic: None,
        ..Default::default()
    });
    let reload_events = drive_until_message::<DocumentLoaded<WorkspaceDocument>>(&mut reloaded);
    assert_eq!(reload_events[0].result, Ok(()));
    reloaded.update();

    assert_eq!(*read_doc::<WorkspaceDocument>(&reloaded), loaded_doc);
    assert_eq!(collect_panes(&mut reloaded), panes);
}

#[test]
fn older_v1_ron_fixture_populates_forward_compatible_defaults_for_absent_fields() {
    let temp = tempdir().expect("tempdir");
    let path = temp.path().join("workspace_minimal_v1.ron");
    fs::write(&path, WORKSPACE_V1_MINIMAL_RON).expect("write minimal v1 fixture");

    let mut app = setup_workspace_app(DocumentStoreConfig {
        path: Some(path.clone()),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        periodic: None,
        ..Default::default()
    });

    let loaded = drive_until_message::<DocumentLoaded<WorkspaceDocument>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));

    let doc = read_doc::<WorkspaceDocument>(&app).clone();
    assert_eq!(doc.version, 1);
    assert_eq!(doc.workspace_id, "ws-minimal-v1");
    assert_eq!(doc.title, "Legacy Minimal Workspace");
    assert!(doc.panes.is_empty());
    assert!(doc.tags.is_empty());
    assert!(!doc.pinned);
    assert_eq!(doc.active_pane, None);
    assert_eq!(doc.zoom_percent, 100);
    assert!(doc.metadata.is_empty());
    assert_eq!(
        doc.layout_flags,
        LayoutFlags {
            show_sidebar: true,
            compact_tabs: false,
        }
    );

    app.world_mut()
        .write_message(DocumentFlushRequest::<WorkspaceDocument>::default());
    let saved = drive_until_message::<DocumentSaved<WorkspaceDocument>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));

    let mut reloaded = setup_workspace_app(DocumentStoreConfig {
        path: Some(path),
        format: DocumentFormat::Ron,
        debounce: Duration::ZERO,
        periodic: None,
        ..Default::default()
    });
    let reload_events = drive_until_message::<DocumentLoaded<WorkspaceDocument>>(&mut reloaded);
    assert_eq!(reload_events[0].result, Ok(()));
    assert_eq!(*read_doc::<WorkspaceDocument>(&reloaded), doc);
}

#[test]
fn versioned_v1_ron_migrates_to_v2_and_persists_upgraded_schema() {
    let temp = tempdir().expect("tempdir");
    let path = temp.path().join("workspace_migrate.ron");
    fs::write(&path, WORKSPACE_V1_RON).expect("write v1 fixture");

    let start = Instant::now();
    let mut app = App::new();
    app.add_plugins(
        DocumentPlugin::<WorkspaceDocumentV2>::new(DocumentStoreConfig {
            path: Some(path.clone()),
            format: DocumentFormat::Ron,
            schema_version: Some(2),
            debounce: Duration::ZERO,
            periodic: None,
            ..Default::default()
        })
        .with_migration(migrate_workspace_v1_to_v2),
    )
    .insert_resource(Clock::fake_at(start, 0));

    let loaded = drive_until_message::<DocumentLoaded<WorkspaceDocumentV2>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].migrated_from, Some(1));
    assert_eq!(loaded[0].result, Ok(()));

    let migrated = read_doc::<WorkspaceDocumentV2>(&app).clone();
    assert_eq!(migrated.version, 2);
    assert_eq!(migrated.workspace_id, "ws-golden-v1");
    assert_eq!(migrated.panes.len(), 3);
    assert_eq!(migrated.layout_mode, "tiled");

    let saved = drive_until_message::<DocumentSaved<WorkspaceDocumentV2>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));

    let mut reloaded = App::new();
    reloaded
        .add_plugins(DocumentPlugin::<WorkspaceDocumentV2>::new(
            DocumentStoreConfig {
                path: Some(path),
                format: DocumentFormat::Ron,
                schema_version: Some(2),
                debounce: Duration::ZERO,
                periodic: None,
                ..Default::default()
            },
        ))
        .insert_resource(Clock::fake_at(Instant::now(), 0));

    let reload_events = drive_until_message::<DocumentLoaded<WorkspaceDocumentV2>>(&mut reloaded);
    assert_eq!(reload_events.len(), 1);
    assert!(reload_events[0].existed);
    assert_eq!(reload_events[0].migrated_from, None);
    assert_eq!(reload_events[0].result, Ok(()));
    assert_eq!(*read_doc::<WorkspaceDocumentV2>(&reloaded), migrated);
}

#[test]
fn corrupt_and_truncated_ron_fail_cleanly_without_panic_and_preserve_files() {
    let temp = tempdir().expect("tempdir");

    for (label, fixture) in [
        ("corrupt", WORKSPACE_CORRUPT_RON),
        ("truncated", WORKSPACE_TRUNCATED_RON),
    ] {
        let strict_path = temp.path().join(format!("{label}_strict.ron"));
        fs::write(&strict_path, fixture).expect("write strict fixture");

        let mut strict_app = setup_workspace_app(DocumentStoreConfig {
            path: Some(strict_path.clone()),
            format: DocumentFormat::Ron,
            recover_corrupt: false,
            debounce: Duration::ZERO,
            periodic: None,
            ..Default::default()
        });
        let loaded = drive_until_message::<DocumentLoaded<WorkspaceDocument>>(&mut strict_app);
        assert_eq!(loaded.len(), 1);
        assert!(matches!(
            loaded[0].result,
            Err(DocumentStoreError::Decode(_))
        ));
        assert_eq!(
            read_state::<WorkspaceDocument>(&strict_app).phase,
            DocumentStorePhase::Failed
        );
        assert_eq!(
            read_state::<WorkspaceDocument>(&strict_app).last_backup,
            None
        );
        assert_eq!(
            fs::read_to_string(&strict_path).expect("strict file preserved"),
            fixture
        );

        let recover_path = temp.path().join(format!("{label}_recover.ron"));
        fs::write(&recover_path, fixture).expect("write recover fixture");

        let mut recover_app = setup_workspace_app(DocumentStoreConfig {
            path: Some(recover_path.clone()),
            format: DocumentFormat::Ron,
            recover_corrupt: true,
            debounce: Duration::ZERO,
            periodic: None,
            ..Default::default()
        });
        let recovered =
            drive_until_message::<DocumentRecovered<WorkspaceDocument>>(&mut recover_app);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].path, recover_path);
        assert!(matches!(recovered[0].error, DocumentStoreError::Decode(_)));
        assert!(!recover_path.exists());
        assert_eq!(
            fs::read_to_string(&recovered[0].backup_path).expect("backup preserved"),
            fixture
        );
        assert_eq!(
            *read_doc::<WorkspaceDocument>(&recover_app),
            WorkspaceDocument::default()
        );
        assert_eq!(
            read_state::<WorkspaceDocument>(&recover_app).phase,
            DocumentStorePhase::Ready
        );

        let codec_path = temp.path().join(format!("{label}_codec.ron"));
        fs::write(&codec_path, fixture).expect("write codec fixture");
        let mut codec_app = App::new();
        codec_app.add_plugins(FileStorePlugin::<RonWorkspaceCodec>::default());
        let ticket = spawn_file_owner(&mut codec_app, codec_path.clone());
        codec_app
            .world_mut()
            .write_message(FileLoadRequest::<RonWorkspaceCodec>::new(ticket));
        let codec_loaded = drive_until_message::<FileLoadResult<RonWorkspaceCodec>>(&mut codec_app);
        assert_eq!(codec_loaded.len(), 1);
        assert!(matches!(codec_loaded[0].result, Err(FileStoreError::Io(_))));
        assert_eq!(
            fs::read_to_string(&codec_path).expect("codec file preserved"),
            fixture
        );
    }

    let valid_path = temp.path().join("codec_roundtrip.ron");
    fs::write(&valid_path, WORKSPACE_V1_RON).expect("write valid codec fixture");
    let mut codec_app = App::new();
    codec_app.add_plugins(FileStorePlugin::<RonWorkspaceCodec>::default());
    let ticket = spawn_file_owner(&mut codec_app, valid_path.clone());
    codec_app
        .world_mut()
        .write_message(FileLoadRequest::<RonWorkspaceCodec>::new(ticket.clone()));
    let loaded = drive_until_message::<FileLoadResult<RonWorkspaceCodec>>(&mut codec_app);
    let snapshot = loaded[0].result.clone().expect("valid v1 load");
    assert_eq!(snapshot.workspace_id, "ws-golden-v1");
    assert_eq!(snapshot.panes.len(), 3);

    codec_app
        .world_mut()
        .write_message(FileSaveRequest::<RonWorkspaceCodec> {
            ticket: ticket.clone(),
            revision: 1,
            snapshot: snapshot.clone(),
        });
    let saved = drive_until_message::<FileSaveResult<RonWorkspaceCodec>>(&mut codec_app);
    assert_eq!(saved[0].result, Ok(()));

    codec_app
        .world_mut()
        .write_message(FileLoadRequest::<RonWorkspaceCodec>::new(ticket));
    let reloaded = drive_until_message::<FileLoadResult<RonWorkspaceCodec>>(&mut codec_app);
    assert_eq!(reloaded[0].result, Ok(snapshot));
}
