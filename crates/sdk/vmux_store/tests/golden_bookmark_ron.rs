use std::collections::BTreeMap;
use std::fs;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::system::Command;
use bevy_reflect::Reflect;
use bevy_world_serialization::DynamicWorldBuilder;
use serde::{Deserialize, Serialize};
use tempfile::tempdir;
use vmux_store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentSaved,
    DocumentStoreConfig, DocumentStoreSet, RestoreValidator, Save, SaveWorldSnapshot, SchemaPlugin,
    Types, ValidatedRestore,
};
use vmux_time::Clock;

const BOOKMARK_SNAPSHOT_V1_RON: &str = include_str!("fixtures/bookmark_snapshot_v1.ron");

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct BookmarkFolderRecord {
    id: String,
    name: String,
    order: u32,
    #[serde(default)]
    smart_folder: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct BookmarkItemRecord {
    id: String,
    title: String,
    url: String,
    order: u32,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    folder_id: Option<String>,
    #[serde(default)]
    badge: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct BookmarkSnapshotDocument {
    version: u32,
    #[serde(default)]
    folders: Vec<BookmarkFolderRecord>,
    #[serde(default)]
    bookmarks: Vec<BookmarkItemRecord>,
    #[serde(default)]
    offered_urls: Vec<String>,
    #[serde(default)]
    pin_order_revision: u32,
    #[serde(default)]
    vm_root_revision: u32,
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkRoot;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkFolder;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkItem;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkPin;

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkId(String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkOrder(u32);

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "golden_bookmark"]
struct BookmarkEntry {
    title: String,
    url: String,
    #[reflect(default)]
    badge: Option<String>,
}

type BookmarkWorldFilter = Or<(
    With<BookmarkRoot>,
    With<BookmarkFolder>,
    With<BookmarkItem>,
    With<BookmarkPin>,
)>;

#[vmux_store::store(
    filter = BookmarkWorldFilter,
    track;
    ChildOf,
    Children,
    Name,
    BookmarkRoot,
    BookmarkFolder,
    BookmarkItem,
    BookmarkPin,
    BookmarkId,
    BookmarkOrder,
    BookmarkEntry
)]
struct GoldenBookmarkWorldSchema;

fn hydrate_bookmark_entities(
    mut loaded: MessageReader<DocumentLoaded<BookmarkSnapshotDocument>>,
    docs: Query<(Entity, &BookmarkSnapshotDocument)>,
    existing: Query<Entity, Or<(With<BookmarkFolder>, With<BookmarkItem>)>>,
    mut commands: Commands,
) {
    if !loaded.read().any(|event| event.result.is_ok()) {
        return;
    }
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let Ok((root_entity, doc)) = docs.single() else {
        return;
    };
    commands.entity(root_entity).insert((BookmarkRoot, Save));
    let mut folder_entities = BTreeMap::new();
    for folder in &doc.folders {
        let entity = commands
            .spawn((
                ChildOf(root_entity),
                BookmarkFolder,
                BookmarkId(folder.id.clone()),
                BookmarkOrder(folder.order),
                Name::new(folder.name.clone()),
                Save,
            ))
            .id();
        folder_entities.insert(folder.id.clone(), entity);
    }
    for item in &doc.bookmarks {
        let parent = item
            .folder_id
            .as_ref()
            .and_then(|id| folder_entities.get(id).copied())
            .unwrap_or(root_entity);
        let mut entity = commands.spawn((
            ChildOf(parent),
            BookmarkItem,
            BookmarkId(item.id.clone()),
            BookmarkOrder(item.order),
            BookmarkEntry {
                title: item.title.clone(),
                url: item.url.clone(),
                badge: item.badge.clone(),
            },
            Save,
        ));
        if item.pinned {
            entity.insert(BookmarkPin);
        }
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

fn setup_bookmark_app(path: PathBuf) -> App {
    let mut app = App::new();
    app.add_plugins((
        SchemaPlugin::<GoldenBookmarkWorldSchema>::default(),
        DocumentPlugin::<BookmarkSnapshotDocument>::new(DocumentStoreConfig {
            path: Some(path),
            format: DocumentFormat::Ron,
            debounce: Duration::ZERO,
            periodic: None,
            ..Default::default()
        }),
    ))
    .add_systems(
        Update,
        hydrate_bookmark_entities.after(DocumentStoreSet::Collect),
    )
    .insert_resource(Clock::fake_at(Instant::now(), 0));
    app
}

fn read_bookmark_doc(app: &App) -> &BookmarkSnapshotDocument {
    app.world()
        .iter_entities()
        .find_map(|entity| entity.get::<BookmarkSnapshotDocument>())
        .expect("bookmark document component")
}

fn collect_bookmark_rows(app: &mut App) -> Vec<(u32, String, BookmarkEntry, bool, Option<String>)> {
    let world = app.world_mut();
    let folder_names: BTreeMap<Entity, String> = world
        .query_filtered::<(Entity, &Name), With<BookmarkFolder>>()
        .iter(world)
        .map(|(entity, name)| (entity, name.as_str().to_string()))
        .collect();
    let mut rows: Vec<(u32, String, BookmarkEntry, bool, Option<String>)> = world
        .query_filtered::<(
            &BookmarkOrder,
            &BookmarkId,
            &BookmarkEntry,
            Has<BookmarkPin>,
            Option<&ChildOf>,
        ), With<BookmarkItem>>()
        .iter(world)
        .map(|(order, id, entry, pinned, parent)| {
            let parent_name = parent.and_then(|rel| folder_names.get(&rel.parent()).cloned());
            (order.0, id.0.clone(), entry.clone(), pinned, parent_name)
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    rows
}

#[test]
fn frozen_v1_bookmark_snapshot_ron_forward_loads_hydrates_schema_and_round_trips() {
    let temp = tempdir().expect("tempdir");
    let doc_path = temp.path().join("bookmarks_v1.ron");
    let world_path = temp.path().join("bookmarks_world_export.ron");
    fs::write(&doc_path, BOOKMARK_SNAPSHOT_V1_RON).expect("write v1 bookmark fixture");

    let mut app = setup_bookmark_app(doc_path.clone());
    let loaded = drive_until_message::<DocumentLoaded<BookmarkSnapshotDocument>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].existed);
    assert_eq!(loaded[0].result, Ok(()));
    app.update();

    let doc = read_bookmark_doc(&app).clone();
    assert_eq!(doc.version, 1);
    assert_eq!(doc.folders.len(), 1);
    assert_eq!(doc.folders[0].smart_folder, None);
    assert_eq!(doc.bookmarks.len(), 2);
    assert_eq!(doc.bookmarks[0].badge, None);
    assert_eq!(doc.pin_order_revision, 0);
    assert_eq!(doc.vm_root_revision, 0);
    assert_eq!(doc.offered_urls, vec!["vmux://start/", "vmux://terminal/"]);

    let expected_rows = vec![
        (
            1,
            "bm-persistence".to_string(),
            BookmarkEntry {
                title: "Persistence Guide".into(),
                url: "vmux://knowledge/persistence".into(),
                badge: None,
            },
            true,
            Some("Architecture".to_string()),
        ),
        (
            2,
            "bm-terminal".to_string(),
            BookmarkEntry {
                title: "Build Terminal".into(),
                url: "vmux://terminal/".into(),
                badge: None,
            },
            false,
            None,
        ),
    ];
    assert_eq!(collect_bookmark_rows(&mut app), expected_rows);

    let filter = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<Types<GoldenBookmarkWorldSchema>>())
        .expect("bookmark schema types")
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
        .with_component_filter(filter.clone())
        .extract_entities(entities.into_iter())
        .build();
    assert!(
        ValidatedRestore::try_from((
            RestoreValidator::from(PhantomData::<BookmarkRoot>),
            &snapshot,
            &*registry,
        ))
        .is_ok()
    );
    assert!(
        ValidatedRestore::try_from((
            RestoreValidator::from((PhantomData::<BookmarkId>, "BookmarkId")),
            &snapshot,
            &*registry,
        ))
        .is_ok()
    );
    drop(registry);

    let saved_entities =
        SaveWorldSnapshot::<BookmarkWorldFilter>::from((world_path.clone(), filter))
            .apply(app.world_mut())
            .expect("export bookmark world ron");
    assert_eq!(saved_entities, 4);
    let world_ron = fs::read_to_string(&world_path).expect("read exported world ron");
    assert!(world_ron.contains("golden_bookmark::BookmarkFolder"));
    assert!(world_ron.contains("golden_bookmark::BookmarkPin"));
    assert!(world_ron.contains("bm-persistence"));
    assert!(world_ron.contains("Architecture"));

    app.world_mut()
        .write_message(DocumentFlushRequest::<BookmarkSnapshotDocument>::default());
    let saved = drive_until_message::<DocumentSaved<BookmarkSnapshotDocument>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));

    let mut reloaded = setup_bookmark_app(doc_path);
    let reload_events =
        drive_until_message::<DocumentLoaded<BookmarkSnapshotDocument>>(&mut reloaded);
    assert_eq!(reload_events[0].result, Ok(()));
    reloaded.update();

    assert_eq!(*read_bookmark_doc(&reloaded), doc);
    assert_eq!(collect_bookmark_rows(&mut reloaded), expected_rows);
}
