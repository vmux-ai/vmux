use super::*;

#[test]
fn activation_failure_or_cancellation_restores_the_previous_package() {
    for cancel in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp").unwrap();
        });
        let mut fixture = Fixture::binary(format!("http://{address}/agent"));
        fixture
            .app
            .insert_resource(ActivationFault(cancel))
            .add_plugins(ActivationFaultPlugin);
        let previous = fixture.directory.path().join("packages/agent");
        std::fs::create_dir_all(&previous).unwrap();
        std::fs::write(previous.join("sentinel"), b"previous package").unwrap();
        fixture.finish();
        server.join().unwrap();
        assert_eq!(
            std::fs::read(previous.join("sentinel")).unwrap(),
            b"previous package"
        );
        assert!(!previous.join("agent").exists());
        assert!(
            fixture
                .app
                .world()
                .get::<Prepared>(fixture.operation)
                .unwrap()
                .0
                .is_err()
        );
        assert_eq!(
            fixture.app.world().get::<OperationState>(fixture.operation),
            Some(&if cancel {
                OperationState::Canceled
            } else {
                OperationState::Failed
            })
        );
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
        let world = fixture.app.world_mut();
        assert!(
            world
                .query::<&StagingFor>()
                .iter(world)
                .all(|owner| owner.0 != fixture.operation)
        );
    }
}

#[test]
fn failed_activation_drains_and_cleans_up_using_native_wakes_only() {
    for cancel in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp").unwrap();
        });
        let mut fixture = Fixture::binary(format!("http://{address}/agent"));
        fixture
            .app
            .insert_resource(ActivationFault(cancel))
            .add_plugins(ActivationFaultPlugin);
        let previous = fixture.directory.path().join("packages/agent");
        std::fs::create_dir_all(&previous).unwrap();
        std::fs::write(previous.join("sentinel"), b"previous package").unwrap();
        let events = fixture.notifications();
        fixture.app.update();
        while fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_none()
        {
            events
                .recv_timeout(std::time::Duration::from_secs(3))
                .expect("cleanup must request its next frame without another input or timer");
            while events.try_recv().is_ok() {}
            fixture.app.update();
        }
        server.join().unwrap();
        assert_eq!(
            std::fs::read(previous.join("sentinel")).unwrap(),
            b"previous package"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
    }
}

#[test]
fn refused_restore_retains_the_backup_and_lease_until_a_new_request_retries() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).unwrap() > 0);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp",
            )
            .unwrap();
    });
    let mut fixture = Fixture::binary(format!("http://{address}/agent"));
    fixture
        .app
        .insert_resource(ActivationFault(false))
        .insert_resource(RestoreObstruction(true))
        .add_plugins((ActivationFaultPlugin, RestoreFaultPlugin));
    let target = fixture.directory.path().join("packages/agent");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("sentinel"), b"previous package").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let activation = loop {
        fixture.app.update();
        let world = fixture.app.world_mut();
        if let Some(entity) = world
            .query_filtered::<Entity, With<RestoreFailed>>()
            .iter(world)
            .next()
        {
            break entity;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "restore was not refused"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    server.join().unwrap();
    let backup = fixture
        .app
        .world()
        .get::<Activation>(activation)
        .unwrap()
        .backup
        .clone();
    assert_eq!(std::fs::read(&target).unwrap(), b"external replacement");
    assert_eq!(
        std::fs::read(backup.join("sentinel")).unwrap(),
        b"previous package"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_none()
    );
    std::fs::remove_file(&target).unwrap();
    let request = fixture
        .app
        .world()
        .get::<Request>(fixture.operation)
        .unwrap()
        .clone();
    let next = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.activation.retry").unwrap(),
            OperationRetained,
            request,
        ))
        .id();
    while fixture.app.world().get::<Released>(next).is_none() {
        fixture.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "new accepted work did not retry restore"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        std::fs::read(target.join("sentinel")).unwrap(),
        b"previous package"
    );
    assert!(!backup.exists());
    assert!(
        fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_none()
    );
}

#[test]
fn staging_cleanup_waits_for_the_long_lane_and_keeps_the_package_lease() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).unwrap() > 0);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp",
            )
            .unwrap();
    });
    let mut fixture = Fixture::binary(format!("http://{address}/agent"));
    let previous = fixture.directory.path().join("packages/agent");
    std::fs::create_dir_all(&previous).unwrap();
    std::fs::write(previous.join("old"), b"previous package").unwrap();
    fixture.app.insert_resource(vmux_job::BlockingRuntime::new(
        vmux_job::blocking::BlockingPool::new("cleanup-short", 1, 32),
        vmux_job::blocking::BlockingPool::new("cleanup-long", 1, 8),
        vmux_job::blocking::BlockingPool::new("cleanup-process", 2, 16),
    ));
    let (entered, started) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let blocker =
        vmux_job::BlockingRuntimeOps(fixture.app.world().resource::<vmux_job::BlockingRuntime>())
            .spawn_long(None, move || {
                entered.send(()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            })
            .unwrap();
    started
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<Prepared>(fixture.operation)
        .is_none()
    {
        fixture.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "package did not reach cleanup"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    server.join().unwrap();
    assert!(
        fixture
            .app
            .world()
            .get::<Prepared>(fixture.operation)
            .unwrap()
            .0
            .is_ok()
    );
    let world = fixture.app.world_mut();
    let staging = world
        .query::<(&Staging, &StagingFor)>()
        .iter(world)
        .find(|(_, owner)| owner.0 == fixture.operation)
        .unwrap()
        .0
        .path
        .clone();
    assert!(staging.is_dir());
    assert!(
        std::fs::read_dir(&staging).unwrap().any(|entry| entry
            .unwrap()
            .path()
            .join("old")
            .is_file())
    );
    assert!(!previous.join("old").exists());
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_none()
    );
    let probe_path = fixture.directory.path().join("short-probe");
    let output = probe_path.clone();
    let probe =
        vmux_job::BlockingRuntimeOps(fixture.app.world().resource::<vmux_job::BlockingRuntime>())
            .spawn(None, move || std::fs::write(output, b"available").unwrap())
            .unwrap();
    while !probe.is_finished() {
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup blocked short IO"
        );
        std::thread::yield_now();
    }
    assert_eq!(std::fs::read(probe_path).unwrap(), b"available");
    release.send(()).unwrap();
    fixture.finish();
    assert!(!staging.exists());
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_none()
    );
    assert!(blocker.is_finished());
}

#[test]
fn failed_staging_cleanup_keeps_ownership_until_a_new_request_retries_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).unwrap() > 0);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp",
            )
            .unwrap();
    });
    let mut fixture = Fixture::binary(format!("http://{address}/agent"));
    fixture.app.insert_resource(vmux_job::BlockingRuntime::new(
        vmux_job::blocking::BlockingPool::new("failure-short", 1, 32),
        vmux_job::blocking::BlockingPool::new("failure-long", 1, 8),
        vmux_job::blocking::BlockingPool::new("failure-process", 2, 16),
    ));
    let (entered, started) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let blocker =
        vmux_job::BlockingRuntimeOps(fixture.app.world().resource::<vmux_job::BlockingRuntime>())
            .spawn_long(None, move || {
                entered.send(()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            })
            .unwrap();
    started
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<Prepared>(fixture.operation)
        .is_none()
    {
        fixture.app.update();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    server.join().unwrap();
    let world = fixture.app.world_mut();
    let (custody, staging) = world
        .query::<(Entity, &Staging, &StagingFor)>()
        .iter(world)
        .find(|(_, _, owner)| owner.0 == fixture.operation)
        .map(|(entity, staging, _)| (entity, staging.path.clone()))
        .unwrap();
    std::fs::remove_dir_all(&staging).unwrap();
    std::fs::write(&staging, b"cleanup obstruction").unwrap();
    release.send(()).unwrap();
    while fixture.app.world().get::<CleanupFailure>(custody).is_none() {
        fixture.app.update();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for _ in 0..3 {
        fixture.app.update();
    }
    assert_eq!(std::fs::read(&staging).unwrap(), b"cleanup obstruction");
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Prepared>(fixture.operation)
            .unwrap()
            .0
            .is_err()
    );
    std::fs::remove_file(&staging).unwrap();
    let removal = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.cleanup.retry").unwrap(),
            OperationRetained,
            RemoveRequest {
                store: PackageStore::at(fixture.directory.path()),
                name: PackageName::parse("agent").unwrap(),
            },
        ))
        .id();
    while fixture.app.world().get::<Released>(removal).is_none() {
        fixture.app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "accepted request did not retry owned cleanup"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(fixture.app.world().get_entity(custody).is_err());
    assert!(
        fixture
            .app
            .world()
            .get::<Released>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.operation)
            .is_none()
    );
    assert!(!fixture.directory.path().join("packages/agent").exists());
    assert!(blocker.is_finished());
}

#[test]
fn cancellation_before_staging_adoption_keeps_the_directory_until_cleanup() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("staging");
    let mut app = App::new();
    app.add_plugins((
        vmux_tool::io::ObservationIoPlugin,
        vmux_artifact::activation::PackageActivationPlugin,
        PackagePreparationPlugin,
    ))
    .insert_resource(vmux_job::BlockingRuntime::new(
        vmux_job::blocking::BlockingPool::new("creation-short", 1, 8),
        vmux_job::blocking::BlockingPool::new("creation-long", 1, 8),
        vmux_job::blocking::BlockingPool::new("creation-process", 1, 8),
    ));
    let (short_release, short_wait) = std::sync::mpsc::channel();
    let (short_started, short_entered) = std::sync::mpsc::channel();
    let short = vmux_job::BlockingRuntimeOps(app.world().resource::<vmux_job::BlockingRuntime>())
        .spawn(None, move || {
            short_started.send(()).unwrap();
            short_wait
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        })
        .unwrap();
    short_entered
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let (long_release, long_wait) = std::sync::mpsc::channel();
    let (long_started, long_entered) = std::sync::mpsc::channel();
    let long = vmux_job::BlockingRuntimeOps(app.world().resource::<vmux_job::BlockingRuntime>())
        .spawn_long(None, move || {
            long_started.send(()).unwrap();
            long_wait
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        })
        .unwrap();
    long_entered
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let transfer = StagingTransfer::default();
    let operation = app
        .world_mut()
        .spawn((
            Operation::bundle("test.staging.creation")
                .unwrap()
                .running(),
            OperationRetained,
            transfer.clone(),
            JobRequest(CreateStaging {
                root: root.clone(),
                transfer,
            }),
        ))
        .id();
    app.update();
    let (finished, finished_wait) = std::sync::mpsc::channel();
    let barrier = vmux_job::BlockingRuntimeOps(app.world().resource::<vmux_job::BlockingRuntime>())
        .spawn(None, move || finished.send(()).unwrap())
        .unwrap();
    short_release.send(()).unwrap();
    finished_wait
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let staging = std::fs::read_dir(&root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    app.world_mut()
        .entity_mut(operation)
        .insert(OperationState::Canceled);
    app.update();
    app.update();
    assert!(
        staging.is_dir(),
        "late native staging must remain owned until the long lane drains"
    );
    long_release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while staging.exists() {
        app.update();
        assert!(
            std::time::Instant::now() < deadline,
            "late staging cleanup did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(short.is_finished() && long.is_finished() && barrier.is_finished());
}
