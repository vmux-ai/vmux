use std::fs;

use bevy_app::App;
use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use bevy_reflect::Reflect;
use bevy_world_serialization::WorldFilter;
use tempfile::tempdir;
use vmux_store::snapshot::{
    LoadSnapshotRequest, LoadWorldSnapshot, SaveEntity, SaveSnapshotRequest, SaveWorldSnapshot,
    SnapshotFailed, SnapshotLoaded, SnapshotPlugin, SnapshotSaved, UnloadEntity,
};

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
struct Label(String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
enum Tier {
    #[default]
    Standard,
    Pinned,
}

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
struct Score {
    points: u32,
    tier: Tier,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct TransientRuntime(u32);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
struct CustomMarker;

fn snapshot_app() -> App {
    let mut app = App::new();
    app.add_plugins(SnapshotPlugin)
        .register_type::<Label>()
        .register_type::<Tier>()
        .register_type::<Score>()
        .register_type::<CustomMarker>();
    app
}

fn drain_messages<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

#[test]
fn save_includes_only_save_entities_and_round_trips_reflected_components() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("world.ron");

    let mut save_app = snapshot_app();
    save_app.world_mut().spawn((
        SaveEntity,
        Name::new("Alpha"),
        Label("primary".into()),
        Score {
            points: 42,
            tier: Tier::Pinned,
        },
        TransientRuntime(99),
    ));
    save_app.world_mut().spawn((
        Name::new("Unsaved"),
        Label("ignored".into()),
        Score {
            points: 7,
            tier: Tier::Standard,
        },
    ));

    save_app.world_mut().write_message(SaveSnapshotRequest {
        path: path.clone(),
        schema_version: 1,
    });
    save_app.update();

    let saved = drain_messages::<SnapshotSaved>(&mut save_app);
    let failed = drain_messages::<SnapshotFailed>(&mut save_app);
    assert!(failed.is_empty(), "unexpected failure: {failed:?}");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].path, path);
    assert_eq!(saved[0].entity_count, 1);
    assert!(path.is_file());

    let ron = fs::read_to_string(&path).expect("read snapshot");
    assert!(ron.contains("Alpha"));
    assert!(ron.contains("primary"));
    assert!(!ron.contains("Unsaved"));
    assert!(!ron.contains("ignored"));

    let mut load_app = snapshot_app();
    load_app
        .world_mut()
        .write_message(LoadSnapshotRequest { path: path.clone() });
    load_app.update();

    let loaded = drain_messages::<SnapshotLoaded>(&mut load_app);
    let load_failed = drain_messages::<SnapshotFailed>(&mut load_app);
    assert!(
        load_failed.is_empty(),
        "unexpected failure: {load_failed:?}"
    );
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].path, path);
    assert_eq!(loaded[0].entity_count, 1);

    let world = load_app.world_mut();
    let entities: Vec<(&Name, &Label, &Score, bool, bool)> = world
        .query::<(
            &Name,
            &Label,
            &Score,
            Has<SaveEntity>,
            Has<TransientRuntime>,
        )>()
        .iter(world)
        .collect();
    assert_eq!(entities.len(), 1);
    assert_eq!(entities[0].0.as_str(), "Alpha");
    assert_eq!(entities[0].1.0, "primary");
    assert_eq!(
        *entities[0].2,
        Score {
            points: 42,
            tier: Tier::Pinned,
        }
    );
    assert!(entities[0].3);
    assert!(!entities[0].4);
}

#[test]
fn load_despawns_unload_entities_while_preserving_retained_entities() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("replace.ron");

    let mut save_app = snapshot_app();
    save_app
        .world_mut()
        .spawn((SaveEntity, Name::new("Fresh"), Label("from-disk".into())));
    save_app.world_mut().write_message(SaveSnapshotRequest {
        path: path.clone(),
        schema_version: 1,
    });
    save_app.update();
    assert_eq!(drain_messages::<SnapshotSaved>(&mut save_app).len(), 1);

    let mut load_app = snapshot_app();
    let stale = load_app
        .world_mut()
        .spawn((UnloadEntity, Name::new("Stale"), Label("old".into())))
        .id();
    let kept = load_app
        .world_mut()
        .spawn((Name::new("Kept"), Label("permanent".into())))
        .id();

    load_app
        .world_mut()
        .write_message(LoadSnapshotRequest { path: path.clone() });
    load_app.update();

    let loaded = drain_messages::<SnapshotLoaded>(&mut load_app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].entity_count, 1);
    assert!(load_app.world().get_entity(stale).is_err());
    assert!(load_app.world().get_entity(kept).is_ok());

    let world = load_app.world_mut();
    let mut labels: Vec<String> = world
        .query::<&Label>()
        .iter(world)
        .map(|label| label.0.clone())
        .collect();
    labels.sort();
    assert_eq!(labels, ["from-disk", "permanent"]);
}

#[test]
fn missing_file_and_corrupt_ron_emit_snapshot_failed_without_unloading() {
    let dir = tempdir().expect("tempdir");
    let missing_path = dir.path().join("does-not-exist.ron");
    let corrupt_path = dir.path().join("corrupt.ron");
    fs::write(&corrupt_path, "not valid ron {{{").expect("write corrupt ron");

    let mut app = snapshot_app();
    let existing = app
        .world_mut()
        .spawn((UnloadEntity, Label("must-survive".into())))
        .id();

    app.world_mut().write_message(LoadSnapshotRequest {
        path: missing_path.clone(),
    });
    app.update();

    let failed = drain_messages::<SnapshotFailed>(&mut app);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].path, missing_path);
    assert!(!failed[0].reason.is_empty());
    assert!(drain_messages::<SnapshotLoaded>(&mut app).is_empty());
    assert!(app.world().get_entity(existing).is_ok());

    app.world_mut().write_message(LoadSnapshotRequest {
        path: corrupt_path.clone(),
    });
    app.update();

    let failed = drain_messages::<SnapshotFailed>(&mut app);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].path, corrupt_path);
    assert!(!failed[0].reason.is_empty());
    assert!(drain_messages::<SnapshotLoaded>(&mut app).is_empty());
    assert!(app.world().get_entity(existing).is_ok());
}

#[test]
fn child_of_relationships_remap_cleanly_across_worlds() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("hierarchy.ron");

    let mut save_app = snapshot_app();
    let parent = save_app
        .world_mut()
        .spawn((SaveEntity, Name::new("Folder"), Label("root".into())))
        .id();
    save_app.world_mut().spawn((
        SaveEntity,
        ChildOf(parent),
        Name::new("Leaf"),
        Label("nested".into()),
    ));

    save_app.world_mut().write_message(SaveSnapshotRequest {
        path: path.clone(),
        schema_version: 1,
    });
    save_app.update();
    let saved = drain_messages::<SnapshotSaved>(&mut save_app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].entity_count, 2);

    let mut load_app = snapshot_app();
    for _ in 0..5 {
        load_app.world_mut().spawn_empty();
    }
    load_app
        .world_mut()
        .write_message(LoadSnapshotRequest { path });
    load_app.update();

    let loaded = drain_messages::<SnapshotLoaded>(&mut load_app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].entity_count, 2);

    let world = load_app.world_mut();
    let mut loaded_parent = None;
    let mut loaded_child_parent = None;
    for (entity, name, parent_rel) in world
        .query::<(Entity, &Name, Option<&ChildOf>)>()
        .iter(world)
    {
        if name.as_str() == "Folder" {
            loaded_parent = Some(entity);
        } else if name.as_str() == "Leaf" {
            loaded_child_parent = parent_rel.map(ChildOf::parent);
        }
    }
    let loaded_parent = loaded_parent.expect("parent entity");
    assert_ne!(loaded_parent, parent);
    assert_eq!(loaded_child_parent, Some(loaded_parent));
}

#[test]
fn world_snapshot_commands_support_custom_filters_and_in_memory_ron() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("custom.ron");

    let mut save_app = snapshot_app();
    save_app
        .world_mut()
        .spawn((CustomMarker, Label("kept".into()), Score::default()));
    save_app
        .world_mut()
        .spawn((SaveEntity, Label("skipped-by-custom-filter".into())));

    let filter = WorldFilter::deny_all()
        .allow::<CustomMarker>()
        .allow::<Label>();
    let saved_count = SaveWorldSnapshot::<With<CustomMarker>>::from((path.clone(), filter))
        .apply(save_app.world_mut())
        .expect("custom save");
    assert_eq!(saved_count, 1);

    let raw = fs::read_to_string(&path).expect("read custom ron");
    let rewritten = raw.replace("kept", "rewritten");

    let mut load_app = snapshot_app();
    let old = load_app
        .world_mut()
        .spawn((CustomMarker, Label("old".into())))
        .id();
    let loaded_count = LoadWorldSnapshot::<With<CustomMarker>>::from((path, rewritten))
        .apply(load_app.world_mut())
        .expect("custom load");
    assert_eq!(loaded_count, 1);
    assert!(load_app.world().get_entity(old).is_err());

    let world = load_app.world_mut();
    let rows: Vec<(&Label, bool)> = world
        .query_filtered::<(&Label, Has<Score>), With<CustomMarker>>()
        .iter(world)
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0.0, "rewritten");
    assert!(!rows[0].1);
}
