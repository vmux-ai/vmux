use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use super::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_test::{TestDriver, TestJobWake, TestTempDir};
use vmux_vm::{Phase, Status};

#[test]
fn offline_host_restores_saved_containers_and_fresh_inventory_replaces_the_cache() {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(2).build());
    let directory = TestTempDir::new("vmux-container-inv-offline").unwrap();
    let settings = Settings::new(directory.path(), "/fixtures/shared");
    let cache_path = Host::inventory_cache_path(&settings);
    std::fs::write(&cache_path, r#"{"version":1,"containers":[{"id":"aaaaaaaaaaaa","name":"account","image":"account:dev","state":"exited","status":"","project":"vmux-cloud","service":"account","dependencies":[],"ports":[]}]}"#).unwrap();
    let mut app = App::new();
    app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin));
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            settings.clone(),
            Revision(0),
            Observed(Status {
                running: false,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths::from(&settings).socket,
                log: vmux_vm::SettingsPaths::from(&settings).log,
                phase: Phase::Stopped,
                failure: None,
            }),
        ))
        .id();
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            world
                .get::<Inventory>(engine)
                .is_some_and(|inventory| inventory.ready)
        })
        .unwrap();
    let rows = app
        .world_mut()
        .run_system_once(move |entries: Query<EntryRow, With<Entry>>| {
            Catalog(&entries).snapshot(engine)
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "account");
    assert_eq!(rows[0].project, "vmux-cloud");
    assert!(
        !app.world()
            .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
            .saving
    );
    app.world_mut().entity_mut(engine).insert((
        Revision(1),
        Observed(Status {
            running: true,
            docker_ready: false,
            socket: vmux_vm::SettingsPaths::from(&settings).socket,
            log: vmux_vm::SettingsPaths::from(&settings).log,
            phase: Phase::Ready,
            failure: None,
        }),
        SnapshotTask {
            revision: Revision(1),
            task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
        },
    ));
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            let store =
                world.resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>();
            world.get::<SnapshotTask>(engine).is_none()
                && !store.dirty
                && !store.saving
                && store.saved_revision > 0
        })
        .unwrap();
    let persisted: CachedInventoryDocument =
        serde_json::from_str(&std::fs::read_to_string(&cache_path).unwrap()).unwrap();
    assert_eq!(persisted.version, 1);
    assert!(persisted.containers.is_empty());
    assert_eq!(
        app.world().get::<Inventory>(engine).unwrap().revision,
        Revision(1)
    );
}

#[test]
fn cache_save_ignores_only_relative_uptime_and_refuses_unknown_versions() {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(2).build());
    let directory = TestTempDir::new("vmux-container-inv-cache").unwrap();
    let settings = Settings::new(directory.path(), "/fixtures/shared");
    let cache_path = Host::inventory_cache_path(&settings);
    let mut container = DockerContainer {
        id: "aaaaaaaaaaaa".into(),
        name: "account".into(),
        image: "account:dev".into(),
        state: "running".into(),
        status: "Up 1 second".into(),
        project: "vmux-cloud".into(),
        service: "account".into(),
        dependencies: Vec::new(),
        ports: Vec::new(),
    };

    let mut app = App::new();
    app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin));
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            settings.clone(),
            Revision(1),
            Observed(Status {
                running: true,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths::from(&settings).socket,
                log: vmux_vm::SettingsPaths::from(&settings).log,
                phase: Phase::Ready,
                failure: None,
            }),
        ))
        .id();
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            world
                .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
                .phase
                == vmux_ecs::store::DocumentStorePhase::Ready
        })
        .unwrap();

    let first = container.clone();
    app.world_mut().entity_mut(engine).insert(SnapshotTask {
        revision: Revision(1),
        task: IoTaskPool::get().spawn(async move { Ok(vec![first]) }),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            let store =
                world.resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>();
            world.get::<SnapshotTask>(engine).is_none()
                && !store.dirty
                && !store.saving
                && store.saved_revision > 0
        })
        .unwrap();
    let rev1 = app
        .world()
        .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
        .saved_revision;
    let before = std::fs::metadata(&cache_path).unwrap().modified().unwrap();

    container.status = "Up 2 hours".into();
    let second = container.clone();
    app.world_mut().entity_mut(engine).insert(SnapshotTask {
        revision: Revision(1),
        task: IoTaskPool::get().spawn(async move { Ok(vec![second]) }),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            world.get::<SnapshotTask>(engine).is_none()
        })
        .unwrap();
    app.update();
    assert_eq!(
        app.world()
            .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
            .saved_revision,
        rev1
    );
    assert_eq!(
        std::fs::metadata(&cache_path).unwrap().modified().unwrap(),
        before
    );

    container.image = "account:new".into();
    let third = container;
    app.world_mut().entity_mut(engine).insert(SnapshotTask {
        revision: Revision(1),
        task: IoTaskPool::get().spawn(async move { Ok(vec![third]) }),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            let store =
                world.resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>();
            world.get::<SnapshotTask>(engine).is_none()
                && !store.dirty
                && !store.saving
                && store.saved_revision > rev1
        })
        .unwrap();
    let persisted: CachedInventoryDocument =
        serde_json::from_str(&std::fs::read_to_string(&cache_path).unwrap()).unwrap();
    assert_eq!(persisted.containers[0].image, "account:new");

    std::fs::write(&cache_path, r#"{"version":99,"containers":[]}"#).unwrap();
    let mut bad_app = App::new();
    bad_app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin));
    bad_app.world_mut().spawn((
        EngineView,
        settings.clone(),
        Revision(0),
        Observed(Status {
            running: false,
            docker_ready: false,
            socket: vmux_vm::SettingsPaths::from(&settings).socket,
            log: vmux_vm::SettingsPaths::from(&settings).log,
            phase: Phase::Stopped,
            failure: None,
        }),
    ));
    TestDriver(&mut bad_app)
        .drive_until(Duration::from_secs(3), |world| {
            world
                .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
                .phase
                == vmux_ecs::store::DocumentStorePhase::Failed
        })
        .unwrap();
    assert!(matches!(
        bad_app
            .world()
            .resource::<vmux_ecs::store::DocumentStoreState<CachedInventoryDocument>>()
            .last_error,
        Some(vmux_ecs::store::DocumentStoreError::UnsupportedVersion {
            found: 99,
            expected: 1,
        })
    ));
}

#[test]
fn stopping_an_engine_retains_known_container_configuration() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin));
    let settings = Settings::new("/fixtures/data", "/fixtures/shared");
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            settings.clone(),
            Revision(1),
            Observed(Status {
                running: false,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths::from(&settings).socket,
                log: vmux_vm::SettingsPaths::from(&settings).log,
                phase: Phase::Stopped,
                failure: None,
            }),
            Inventory {
                ready: true,
                ..Default::default()
            },
            NextPoll(Instant::now()),
        ))
        .id();
    let entry = app
        .world_mut()
        .spawn((
            Entry,
            Id("aaaaaaaaaaaa".into()),
            Name::new("account"),
            Image("account:dev".into()),
            State {
                state: "exited".into(),
                status: String::new(),
            },
            Compose {
                project: "cloud".into(),
                service: "account".into(),
            },
            Ports(Vec::new()),
            ChildOf(engine),
        ))
        .id();
    app.update();
    assert!(app.world().get::<Entry>(entry).is_some());
    assert!(app.world().get::<Inventory>(engine).unwrap().ready);
    let rows = app
        .world_mut()
        .run_system_once(move |entries: Query<EntryRow, With<Entry>>| {
            Catalog(&entries).snapshot(engine)
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].image, "account:dev");
    assert_eq!(rows[0].project, "cloud");
}

#[test]
fn a_snapshot_started_before_completion_cannot_replace_current_entries() {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(1).build());
    let mut app = App::new();
    app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin));
    let settings = Settings::new("/fixtures/data", "/fixtures/shared");
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            settings.clone(),
            Revision(1),
            Observed(Status {
                running: true,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths::from(&settings).socket,
                log: vmux_vm::SettingsPaths::from(&settings).log,
                phase: Phase::Ready,
                failure: None,
            }),
            Inventory {
                ready: true,
                ..Default::default()
            },
            NextPoll(Instant::now()),
            SnapshotTask {
                revision: Revision(0),
                task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
            },
        ))
        .id();
    let entry = app
        .world_mut()
        .spawn((
            Entry,
            Id("aaaaaaaaaaaa".into()),
            Name::new("kept"),
            Image("image".into()),
            State {
                state: "running".into(),
                status: "Up".into(),
            },
            Compose {
                project: "cloud".into(),
                service: "web".into(),
            },
            Ports(Vec::new()),
            ChildOf(engine),
        ))
        .id();
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(2), |world| {
            world.get::<SnapshotTask>(engine).is_none()
        })
        .unwrap();
    assert!(app.world().get::<Entry>(entry).is_some());
    assert_eq!(
        app.world().get::<Inventory>(engine).unwrap().revision,
        Revision(0)
    );
    app.world_mut().entity_mut(engine).insert(SnapshotTask {
        revision: Revision(1),
        task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(2), |world| {
            world.get::<SnapshotTask>(engine).is_none()
        })
        .unwrap();
    assert!(app.world().get::<Entry>(entry).is_none());
    assert_eq!(
        app.world().get::<Inventory>(engine).unwrap().revision,
        Revision(1)
    );
}

#[test]
fn poll_registers_job_wake_on_pending_snapshot_task() {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(2).build());
    let (wake, wakes) = TestJobWake::channel(8);
    let mut app = App::new();
    app.add_plugins((vmux_ecs::time::TimePlugin, InventoryPlugin))
        .insert_resource(wake);
    let gate = Arc::new(Mutex::new((false, None::<Waker>)));
    let gate_task = Arc::clone(&gate);
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            Inventory::default(),
            NextPoll(Instant::now() + Duration::from_secs(60)),
            Revision(1),
            SnapshotTask {
                revision: Revision(1),
                task: IoTaskPool::get().spawn(async move {
                    std::future::poll_fn(|cx| {
                        let mut s = gate_task.lock().unwrap();
                        if s.0 {
                            Poll::Ready(())
                        } else {
                            s.1 = Some(cx.waker().clone());
                            Poll::Pending
                        }
                    })
                    .await;
                    Ok(Vec::new())
                }),
            },
        ))
        .id();
    app.update();
    let _ = wakes.try_iter().count();
    let waker = {
        let mut s = gate.lock().unwrap();
        s.0 = true;
        s.1.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
    wakes
        .recv_timeout(Duration::from_secs(2))
        .expect("pending snapshot task should fire job wake");
    app.update();
    assert!(app.world().get::<SnapshotTask>(engine).is_none());
}
