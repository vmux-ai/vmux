use std::any::TypeId;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, AppExit};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_reflect::Reflect;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::time::{BackoffPolicy, Clock, ClockAdvanced};
use vmux_app::store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, Save, SchemaPlugin, State, StoreDomain, StorePath,
    StoreWriteRequest, StoreWriteResult,
};

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
struct Entry;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Label(String);

#[vmux_store::store(track; Entry, Label)]
struct EntryStore;

#[derive(Resource, Default)]
struct WriteLog {
    requests: Vec<(Entity, PathBuf, u64, bool)>,
    fail_remaining: usize,
    auto_complete: bool,
}

fn handle_write(
    request: On<StoreWriteRequest<EntryStore>>,
    mut log: ResMut<WriteLog>,
    mut commands: Commands,
) {
    log.requests.push((
        request.entity,
        request.path.clone(),
        request.revision,
        request.flush,
    ));
    if !log.auto_complete {
        return;
    }
    if log.fail_remaining > 0 {
        log.fail_remaining -= 1;
        commands.trigger(StoreWriteResult::<EntryStore>::from((
            request.entity,
            request.revision,
            Err("simulated disk error".into()),
        )));
    } else {
        commands.trigger(StoreWriteResult::<EntryStore>::from((
            request.entity,
            request.revision,
            Ok(()),
        )));
    }
}

#[test]
fn macro_dirty_tracking_debounces_tracks_single_flight_and_flushes_on_exit() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .insert_resource(WriteLog {
            requests: Vec::new(),
            fail_remaining: 0,
            auto_complete: false,
        })
        .add_plugins((
            VmuxEcsPlugin,
            SchemaPlugin::<EntryStore>::default(),
            AutoSavePlugin::<EntryStore>::default(),
        ))
        .add_observer(handle_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<EntryStore>::default(),
            StorePath::from("/tmp/consumer-entries.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(500),
                periodic: Some(Duration::from_secs(2)),
                retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(8))),
            },
        ))
        .id();

    let entry = app.world_mut().spawn((Entry, Label("first".into()))).id();
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert!(app.world().resource::<WriteLog>().requests.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(300)));
    app.world_mut().get_mut::<Label>(entry).unwrap().0 = "second".into();
    app.update();
    assert!(app.world().resource::<WriteLog>().requests.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(300)));
    app.update();
    assert!(app.world().resource::<WriteLog>().requests.is_empty());

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(200)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 1);
    let first_rev = app.world().resource::<WriteLog>().requests[0].2;
    assert_eq!(
        app.world().get::<State>(store).unwrap().saving,
        Some(first_rev)
    );

    app.world_mut().entity_mut(entry).remove::<Label>();
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 1);

    app.world_mut()
        .trigger(StoreWriteResult::<EntryStore>::from((
            store,
            first_rev + 10,
            Ok(()),
        )));
    app.update();
    assert_eq!(
        app.world().get::<State>(store).unwrap().saving,
        Some(first_rev)
    );

    app.world_mut()
        .trigger(StoreWriteResult::<EntryStore>::from((
            store,
            first_rev,
            Ok(()),
        )));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert_eq!(
        app.world().get::<State>(store).unwrap().loaded,
        Some(first_rev)
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(500)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 2);
    let second_rev = app.world().resource::<WriteLog>().requests[1].2;
    assert!(second_rev > first_rev);
    app.world_mut()
        .trigger(StoreWriteResult::<EntryStore>::from((
            store,
            second_rev,
            Ok(()),
        )));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_none());

    app.world_mut().despawn(entry);
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 2);

    app.world_mut().write_message(AppExit::Success);
    app.update();
    let requests = &app.world().resource::<WriteLog>().requests;
    assert_eq!(requests.len(), 3);
    assert!(requests[2].3);
    assert_eq!(requests[2].1, PathBuf::from("/tmp/consumer-entries.ron"));
}

#[test]
fn autosave_backs_off_exponentially_and_recovers_when_storage_succeeds() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .insert_resource(WriteLog {
            requests: Vec::new(),
            fail_remaining: 2,
            auto_complete: true,
        })
        .add_plugins((
            VmuxEcsPlugin,
            SchemaPlugin::<EntryStore>::default(),
            AutoSavePlugin::<EntryStore>::default(),
        ))
        .add_observer(handle_write);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<EntryStore>::default(),
            StorePath::from("/tmp/consumer-retry.ron"),
            AutoSavePolicy {
                debounce: Duration::from_millis(100),
                periodic: None,
                retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4))),
            },
        ))
        .id();

    app.world_mut().spawn((Entry, Label("retry".into())));
    app.update();
    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(100)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 1);
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert_eq!(
        app.world().get::<State>(store).unwrap().error.as_deref(),
        Some("simulated disk error")
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(900)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 1);

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(100)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 2);
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 2);

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert_eq!(app.world().resource::<WriteLog>().requests.len(), 3);
    let state = app.world().get::<State>(store).unwrap();
    assert!(state.dirty.is_none());
    assert!(state.error.is_none());
    assert!(state.loaded.is_some());
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct StandaloneItem(String);

#[vmux_store::store(filter = With<StandaloneItem>, track; StandaloneItem)]
struct StandaloneStore;

#[derive(Resource, Default)]
struct StandaloneWrites(Vec<(Entity, PathBuf, u64, bool)>);

fn handle_standalone_write(
    request: On<vmux_app::store::StoreWriteRequest<StandaloneStore>>,
    mut writes: ResMut<StandaloneWrites>,
    mut commands: Commands,
) {
    writes.0.push((
        request.entity,
        request.path.clone(),
        request.revision,
        request.flush,
    ));
    commands.trigger(vmux_app::store::StoreWriteResult::<StandaloneStore>::from(
        (request.entity, request.revision, Ok(())),
    ));
}

#[test]
fn standalone_vmux_store_macro_and_autosave_work_without_vmux_ecs_store() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .init_resource::<StandaloneWrites>()
        .add_plugins((
            vmux_app::store::SchemaPlugin::<StandaloneStore>::default(),
            vmux_app::store::AutoSavePlugin::<StandaloneStore>::default(),
        ))
        .add_observer(handle_standalone_write);

    let store = app
        .world_mut()
        .spawn((
            vmux_app::store::AutoSave::<StandaloneStore>::default(),
            vmux_app::store::StorePath::from("/tmp/standalone.ron"),
            vmux_app::store::AutoSavePolicy::IMMEDIATE,
        ))
        .id();

    app.world_mut().spawn(StandaloneItem("alpha".into()));
    app.update();

    let writes = &app.world().resource::<StandaloneWrites>().0;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, store);
    assert_eq!(writes[0].1, PathBuf::from("/tmp/standalone.ron"));
    assert!(!writes[0].3);
    assert!(
        app.world()
            .get::<vmux_app::store::State>(store)
            .unwrap()
            .dirty
            .is_none()
    );
}

#[derive(Component, Reflect)]
#[reflect(Component)]
struct TransientAmount(i32);

#[derive(Component, Reflect)]
#[reflect(Component)]
struct TransientLabel(String);

#[vmux_ecs::types(TransientAmount, TransientLabel)]
struct TransientDeclaration;

enum ExplicitTestStore {}

#[vmux_store::store(domain = ExplicitTestStore; TransientAmount)]
struct DurableAmount;

#[test]
fn reflection_only_registration_is_transient_and_keeps_explicit_store_metadata() {
    let mut app = App::new();
    app.add_plugins(vmux_ecs::types::TypesPlugin::<TransientDeclaration>::default());
    let entity = app.world_mut().spawn(TransientAmount(7)).id();
    assert!(app.world().get::<Save>(entity).is_none());
    {
        let registry = app.world().resource::<AppTypeRegistry>().read();
        assert!(
            registry
                .get(TypeId::of::<TransientAmount>())
                .unwrap()
                .data::<StoreDomain<ExplicitTestStore>>()
                .is_none()
        );
    }
    app.add_plugins((
        SchemaPlugin::<DurableAmount>::default(),
        vmux_ecs::types::TypesPlugin::<TransientDeclaration>::default(),
    ));
    let registry = app.world().resource::<AppTypeRegistry>().read();
    assert!(
        registry
            .get(TypeId::of::<TransientAmount>())
            .unwrap()
            .data::<StoreDomain<ExplicitTestStore>>()
            .is_some()
    );
    assert!(
        registry
            .get(TypeId::of::<TransientLabel>())
            .unwrap()
            .data::<StoreDomain<ExplicitTestStore>>()
            .is_none()
    );
    assert!(app.world().get::<Save>(entity).is_none());
}
