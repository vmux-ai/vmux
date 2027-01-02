use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::AppExit;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_reflect::{Reflect, Typed, tuple_struct::DynamicTupleStruct};
use bevy_world_serialization::{DynamicEntity, DynamicWorld};
use vmux_time::{BackoffPolicy, Clock, ClockAdvanced};

use super::*;

enum SharedDomain {}

type SharedStored = StoreDomain<SharedDomain>;

#[test]
fn restoration_blocks_saves_until_runtime_resolution_commits() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<NoteStore>::default(),
            StorePath::from("/tmp/restoring-notes.ron"),
            AutoSavePolicy {
                debounce: Duration::ZERO,
                periodic: None,
                retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4))),
            },
        ))
        .id();
    app.world_mut().get_mut::<State>(store).unwrap().phase = Phase::Materialize;
    app.world_mut().spawn((Note, NoteBody("v1".into())));
    app.update();
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    app.world_mut().get_mut::<State>(store).unwrap().phase = Phase::Resolve;
    app.update();
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    app.world_mut().get_mut::<State>(store).unwrap().phase = Phase::Ready;
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);
}

#[derive(Component, Reflect)]
#[reflect(Component)]
struct Saved;

#[derive(Component, Reflect)]
#[reflect(Component)]
struct Transient;

#[derive(Component, Reflect)]
struct Root;

#[test]
fn restore_ownership_rejects_cycles_and_missing_owners_but_allows_runtime_roots() {
    let root = Entity::from_bits(1);
    let child = Entity::from_bits(2);
    let runtime = Entity::from_bits(3);
    let validator = RestoreValidator::from(PhantomData::<Root>);
    let mut snapshot = DynamicWorld {
        resources: Vec::new(),
        entities: vec![
            DynamicEntity {
                entity: root,
                components: vec![Box::new(Root), Box::new(ChildOf(runtime))],
            },
            DynamicEntity {
                entity: child,
                components: vec![Box::new(ChildOf(root))],
            },
        ],
    };
    let registry = TypeRegistry::default();
    assert!(ValidatedRestore::try_from((validator, &snapshot, &registry)).is_ok());
    snapshot.entities[1].components = vec![Box::new(ChildOf(runtime))];
    assert!(
        ValidatedRestore::try_from((validator, &snapshot, &registry))
            .unwrap_err()
            .to_string()
            .contains("missing owner")
    );
    snapshot.entities[1].components = vec![Box::new(ChildOf(root))];
    snapshot.entities[0].components = vec![Box::new(Root), Box::new(ChildOf(child))];
    assert!(
        ValidatedRestore::try_from((validator, &snapshot, &registry))
            .unwrap_err()
            .to_string()
            .contains("ownership cycle")
    );
}

#[derive(Component, Reflect, PartialEq, Eq, Hash)]
struct UniqueKey(String);

#[test]
fn restore_unique_validator_rejects_duplicates_and_malformed_dynamic_values() {
    let mut registry = TypeRegistry::default();
    registry.register::<UniqueKey>();
    let validator = RestoreValidator::from((PhantomData::<UniqueKey>, "UniqueKey"));
    let duplicate_snapshot = DynamicWorld {
        resources: Vec::new(),
        entities: vec![
            DynamicEntity {
                entity: Entity::from_bits(1),
                components: vec![Box::new(UniqueKey("a".into()))],
            },
            DynamicEntity {
                entity: Entity::from_bits(2),
                components: vec![Box::new(UniqueKey("a".into()))],
            },
        ],
    };
    assert!(matches!(
        ValidatedRestore::try_from((validator, &duplicate_snapshot, &registry)),
        Err(RestoreValidationError::DuplicateComponent(_))
    ));

    let mut malformed = DynamicTupleStruct::default();
    malformed.set_represented_type(Some(<UniqueKey as Typed>::type_info()));
    let malformed_snapshot = DynamicWorld {
        resources: Vec::new(),
        entities: vec![DynamicEntity {
            entity: Entity::from_bits(3),
            components: vec![Box::new(malformed)],
        }],
    };
    assert!(matches!(
        ValidatedRestore::try_from((validator, &malformed_snapshot, &registry)),
        Err(RestoreValidationError::InvalidComponent { .. })
    ));
}

#[derive(Resource, Default)]
struct DirtyCount(u32);

impl DirtyCount {
    fn record(_: On<Dirty<SharedDomain>>, mut count: ResMut<Self>) {
        count.0 += 1;
    }
}

#[test]
fn shared_component_registration_does_not_duplicate_dirty_notifications() {
    let mut app = App::new();
    app.add_plugins((
        RegisterDomainPlugin::<SharedDomain, Saved>::default(),
        RegisterDomainPlugin::<SharedDomain, Saved>::default(),
    ))
    .init_resource::<DirtyCount>()
    .add_observer(DirtyCount::record);
    app.world_mut().spawn((Save, Saved));
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 1);
}

#[crate::store(domain = SharedDomain, track; Saved)]
struct SharedStore;

#[test]
fn tracked_schemas_preserve_domain_membership_and_deduplicate_change_tracking() {
    let mut app = App::new();
    app.add_plugins(SchemaPlugin::<SharedStore>::default())
        .register_type::<Transient>()
        .init_resource::<DirtyCount>()
        .add_observer(DirtyCount::record);
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let domain = SharedStored::filter(&registry);
    assert!(domain.is_allowed::<Saved>());
    assert!(!domain.is_allowed::<Transient>());
    assert!(!StoreDomain::<SharedStore>::filter(&registry).is_allowed::<Saved>());
    drop(registry);
    let entity = app.world_mut().spawn((Save, Saved)).id();
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 1);
    app.add_plugins(RegisterDomainPlugin::<SharedDomain, Saved>::default());
    app.world_mut().entity_mut(entity).insert(Saved);
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 2);
    app.world_mut().entity_mut(entity).remove::<Saved>();
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 3);
}

#[test]
fn runtime_component_updates_do_not_request_domain_saves() {
    let mut app = App::new();
    app.add_plugins((
        RegisterDomainPlugin::<SharedDomain, Saved>::default(),
        TrackDomainPlugin::<SharedDomain, With<Save>, Save>::default(),
    ))
    .init_resource::<DirtyCount>()
    .add_observer(DirtyCount::record);
    let entity = app.world_mut().spawn(Saved).id();
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 0);
    app.world_mut().entity_mut(entity).insert(Saved);
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 0);
    app.world_mut().entity_mut(entity).remove::<Saved>();
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 0);
    app.world_mut().entity_mut(entity).insert((Save, Saved));
    app.update();
    assert!(app.world().resource::<DirtyCount>().0 > 0);
    app.world_mut().resource_mut::<DirtyCount>().0 = 0;
    app.world_mut().entity_mut(entity).remove::<Saved>();
    app.update();
    assert!(app.world().resource::<DirtyCount>().0 > 0);
    app.world_mut().resource_mut::<DirtyCount>().0 = 0;
    app.world_mut().entity_mut(entity).despawn();
    app.update();
    assert!(app.world().resource::<DirtyCount>().0 > 0);
}

#[crate::store(Saved)]
struct FeatureStore;

type FeatureStored = StoreDomain<FeatureStore>;

#[test]
fn feature_registration_builds_the_component_allowlist() {
    let mut app = App::new();
    app.add_plugins(RegisterDomainPlugin::<SharedDomain, Saved>::default())
        .register_type::<Transient>();
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let filter = SharedStored::filter(&registry);

    assert!(filter.is_allowed::<Saved>());
    assert!(!filter.is_allowed::<Transient>());
}

#[test]
fn store_schemas_build_independent_allowlists() {
    let mut app = App::new();
    app.add_plugins((
        SchemaPlugin::<FeatureStore>::default(),
        RegisterDomainPlugin::<SharedDomain, Transient>::default(),
    ));
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let feature = FeatureStored::filter(&registry);
    let shared = SharedStored::filter(&registry);

    assert!(feature.is_allowed::<Saved>());
    assert!(!feature.is_allowed::<Transient>());
    assert!(!shared.is_allowed::<Saved>());
    assert!(shared.is_allowed::<Transient>());
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Note;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct NoteBody(String);

#[crate::store(filter = With<Note>, track; Note, NoteBody)]
struct NoteStore;

#[derive(Resource, Default)]
struct RecordedWrites(Vec<(Entity, PathBuf, u64, bool)>);

fn record_note_write(
    request: On<StoreWriteRequest<NoteStore>>,
    mut writes: ResMut<RecordedWrites>,
) {
    writes.0.push((
        request.entity,
        request.path.clone(),
        request.revision,
        request.flush,
    ));
}

#[test]
fn autosave_tracks_macro_changes_debounces_and_flushes_periodically() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .init_resource::<DirtyCount>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write)
        .add_observer(DirtyCount::record);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<NoteStore>::default(),
            StorePath::from("/tmp/notes.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(500),
                periodic: Some(Duration::from_secs(2)),
                retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(8))),
            },
        ))
        .id();

    let note = app.world_mut().spawn((Note, NoteBody("v1".into()))).id();
    app.update();
    assert_eq!(app.world().resource::<DirtyCount>().0, 0);
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(300)));
    app.world_mut().get_mut::<NoteBody>(note).unwrap().0 = "v2".into();
    app.update();
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(300)));
    app.update();
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(200)));
    app.update();
    let writes = &app.world().resource::<RecordedWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, store);
    assert_eq!(writes[0].1, PathBuf::from("/tmp/notes.ron"));
    assert!(!writes[0].3);
    let first_rev = writes[0].2;

    app.world_mut().entity_mut(note).remove::<NoteBody>();
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            first_rev + 99,
            Ok(()),
        )));
    app.update();
    assert_eq!(
        app.world().get::<State>(store).unwrap().saving,
        Some(first_rev)
    );

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            first_rev,
            Ok(()),
        )));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 2);
    let second_rev = app.world().resource::<RecordedWrites>().0[1].2;
    assert!(second_rev > first_rev);
    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            second_rev,
            Ok(()),
        )));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_none());

    app.world_mut().despawn(note);
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    for _ in 0..5 {
        let _ = ClockAdvanced::from((&*clock, Duration::from_millis(400)));
        app.world_mut().trigger(Dirty::<NoteStore>::default());
        app.update();
    }
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 3);
}

#[test]
fn autosave_retries_with_backoff_and_flushes_on_exit() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<NoteStore>::default(),
            StorePath::from("/tmp/retry-notes.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(100),
                periodic: None,
                retry: BackoffPolicy {
                    max_attempts: Some(2),
                    ..BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4)))
                },
            },
        ))
        .id();

    app.world_mut().spawn((Note, NoteBody("initial".into())));
    app.update();
    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(100)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);
    let rev = app.world().resource::<RecordedWrites>().0[0].2;

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            rev,
            Err("disk full".into()),
        )));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert_eq!(
        app.world().get::<State>(store).unwrap().error.as_deref(),
        Some("disk full")
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 2);

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            rev,
            Err("still full".into()),
        )));
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 2);

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 3);

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            rev,
            Err("exhausted".into()),
        )));
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(10)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 3);

    app.world_mut().write_message(AppExit::Success);
    app.update();
    let writes = &app.world().resource::<RecordedWrites>().0;
    assert_eq!(writes.len(), 4);
    assert!(writes[3].3);
}

#[test]
fn periodic_save_runs_when_mutation_occurs_on_periodic_deadline_frame() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write);

    app.world_mut().spawn((
        AutoSave::<NoteStore>::default(),
        StorePath::from("/tmp/periodic-same-frame.ron"),
        AutoSavePolicy {
            debounce: Duration::from_millis(500),
            periodic: Some(Duration::from_secs(2)),
            retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(8))),
        },
    ));

    let note = app.world_mut().spawn((Note, NoteBody("v0".into()))).id();
    app.update();
    assert!(app.world().resource::<RecordedWrites>().0.is_empty());

    for step in 1..=4 {
        let _ = ClockAdvanced::from((&*clock, Duration::from_millis(400)));
        app.world_mut().get_mut::<NoteBody>(note).unwrap().0 = format!("v{step}");
        app.update();
        assert!(app.world().resource::<RecordedWrites>().0.is_empty());
    }

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(400)));
    app.world_mut().get_mut::<NoteBody>(note).unwrap().0 = "v5".into();
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);
}

#[test]
fn retry_save_runs_when_mutation_occurs_on_retry_deadline_frame() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<NoteStore>::default(),
            StorePath::from("/tmp/retry-same-frame.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(500),
                periodic: None,
                retry: BackoffPolicy {
                    max_attempts: Some(1),
                    ..BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4)))
                },
            },
        ))
        .id();

    let note = app.world_mut().spawn((Note, NoteBody("v0".into()))).id();
    app.update();
    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);
    let rev = app.world().resource::<RecordedWrites>().0[0].2;

    app.world_mut()
        .trigger(StoreWriteResult::<NoteStore>::from((
            store,
            rev,
            Err("disk full".into()),
        )));
    app.update();

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.world_mut().get_mut::<NoteBody>(note).unwrap().0 = "v1".into();
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 2);
}

#[test]
fn flush_on_exit_flushes_dirty_edit_made_while_async_save_is_in_flight() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<RecordedWrites>()
        .add_plugins((
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
        ))
        .add_observer(record_note_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<NoteStore>::default(),
            StorePath::from("/tmp/exit-during-inflight.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(500),
                periodic: None,
                retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4))),
            },
        ))
        .id();

    let note = app.world_mut().spawn((Note, NoteBody("v0".into()))).id();
    app.update();
    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    let writes = &app.world().resource::<RecordedWrites>().0;
    assert_eq!(writes.len(), 1);
    assert!(!writes[0].3);
    let first_rev = writes[0].2;

    app.world_mut().get_mut::<NoteBody>(note).unwrap().0 = "v1".into();
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert_eq!(
        app.world().get::<State>(store).unwrap().saving,
        Some(first_rev)
    );

    app.world_mut().write_message(AppExit::Success);
    app.update();

    let writes = &app.world().resource::<RecordedWrites>().0;
    assert_eq!(writes.len(), 2);
    assert!(writes[1].3);
    assert!(writes[1].2 > first_rev);
    assert!(app.world().get::<State>(store).unwrap().dirty.is_none());
}

#[test]
fn store_plugin_composes_schema_and_autosave_and_raw_reexports_plumbing() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock)
        .init_resource::<RecordedWrites>()
        .add_plugins(StorePlugin::<NoteStore>::default())
        .add_observer(record_note_write);

    let types = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<raw::Types<NoteStore>>())
        .expect("Types<NoteStore> component");
    assert!(types.filter.is_allowed::<Note>());
    assert!(types.filter.is_allowed::<NoteBody>());

    app.world_mut().spawn((
        raw::AutoSave::<NoteStore>::default(),
        raw::StorePath::from("/tmp/store-plugin-notes.ron"),
        raw::AutoSavePolicy::IMMEDIATE,
    ));
    app.world_mut()
        .spawn((Note, NoteBody("via-store-plugin".into())));
    app.update();
    assert_eq!(app.world().resource::<RecordedWrites>().0.len(), 1);
}
