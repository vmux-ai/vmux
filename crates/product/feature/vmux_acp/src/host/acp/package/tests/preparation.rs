use super::*;

#[test]
fn removing_a_package_preserves_foreign_or_replaced_bin_entries() {
    for replacement in ["owned", "relative", "foreign", "file"] {
        let directory = tempfile::tempdir().unwrap();
        let store = PackageStore::at(directory.path());
        let foo = PackageName::parse("foo").unwrap();
        let bar = PackageName::parse("bar").unwrap();
        let link = PackageName::parse("shared").unwrap();
        let binary = PackagePath::parse("server").unwrap();
        std::fs::create_dir_all(store.package_dir(&foo)).unwrap();
        std::fs::create_dir_all(store.package_dir(&bar)).unwrap();
        std::fs::write(store.package_dir(&foo).join("server"), b"foo").unwrap();
        std::fs::write(store.package_dir(&bar).join("server"), b"bar").unwrap();
        store
            .write_receipt(
                &foo,
                &Receipt {
                    name: foo.clone(),
                    version: Some("1".into()),
                    source_id: "fixture:foo".into(),
                    bin: [(link.clone(), binary.clone())].into_iter().collect(),
                },
            )
            .unwrap();
        store.link_bin(&foo, &binary, &link).unwrap();
        let path = store.bin_dir().join(link.as_str());
        match replacement {
            "relative" => {
                std::fs::remove_file(&path).unwrap();
                std::os::unix::fs::symlink("../packages/foo/server", &path).unwrap();
            }
            "foreign" => store.link_bin(&bar, &binary, &link).unwrap(),
            "file" => {
                std::fs::remove_file(&path).unwrap();
                std::fs::write(&path, b"replacement").unwrap();
            }
            "owned" => {}
            _ => unreachable!(),
        }
        let mut app = App::new();
        app.add_plugins((
            vmux_job::JobsPlugin,
            vmux_tool::io::ObservationIoPlugin,
            vmux_artifact::activation::PackageActivationPlugin,
            PackagePreparationPlugin,
        ));
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.package.remove").unwrap(),
                OperationRetained,
                RemoveRequest {
                    store: store.clone(),
                    name: foo.clone(),
                },
            ))
            .id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.world().get::<Released>(operation).is_none() {
            app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "package removal did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(app.world().get::<Removed>(operation).unwrap().0.is_ok());
        assert!(!store.package_dir(&foo).exists());
        assert_eq!(
            std::fs::read(store.package_dir(&bar).join("server")).unwrap(),
            b"bar"
        );
        if matches!(replacement, "owned" | "relative") {
            assert!(
                path.symlink_metadata().is_err(),
                "owned link was left dangling"
            );
        } else {
            let expected = if replacement == "foreign" {
                &b"bar"[..]
            } else {
                &b"replacement"[..]
            };
            assert_eq!(
                std::fs::read(&path).unwrap(),
                expected,
                "{replacement}: another owner's bin entry was deleted"
            );
        }
    }
}

#[test]
fn cached_binary_reuse_is_bound_to_the_current_archive_and_digest() {
    for change in ["url", "digest", "refused", "missing", "unchanged"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = if matches!(change, "url" | "digest" | "refused") {
            2
        } else {
            1
        };
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut received = 0;
            while received < requests && std::time::Instant::now() < deadline {
                let (mut stream, _) = match listener.accept() {
                    Ok(stream) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut request = [0; 1024];
                assert!(stream.read(&mut request).unwrap() > 0);
                let bytes = if received == 1 && change == "digest" {
                    &b"new vmux agent"[..]
                } else {
                    &b"hello vmux lsp"[..]
                };
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .as_bytes(),
                    )
                    .unwrap();
                stream.write_all(bytes).unwrap();
                received += 1;
            }
            received
        });
        let mut fixture = Fixture::binary(format!("http://{address}/agent"));
        fixture.finish();
        assert!(
            fixture
                .app
                .world()
                .get::<Prepared>(fixture.operation)
                .unwrap()
                .0
                .is_ok()
        );
        let receipt_path = fixture
            .directory
            .path()
            .join("packages/agent/vmux-receipt.json");
        let committed_receipt = std::fs::read(&receipt_path).unwrap();
        let mut request = fixture
            .app
            .world()
            .get::<Request>(fixture.operation)
            .unwrap()
            .clone();
        let target = request
            .agent
            .distribution
            .binary
            .as_mut()
            .unwrap()
            .get_mut(Distribution::host_target().unwrap())
            .unwrap();
        match change {
            "url" => target.archive = format!("http://{address}/replacement"),
            "digest" | "refused" => {
                target.sha256 = Some(
                    Sha256Digest::parse(
                        "f8ddc3f48626137d094471efc6c1cd6f19fc9492450d4665eb3936941beffdd3",
                    )
                    .unwrap(),
                )
            }
            "missing" => target.sha256 = None,
            "unchanged" => {}
            _ => unreachable!(),
        }
        fixture.operation = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.binary.reuse").unwrap(),
                OperationRetained,
                request,
            ))
            .id();
        fixture.finish();
        let received = server.join().unwrap();
        let result = &fixture
            .app
            .world()
            .get::<Prepared>(fixture.operation)
            .unwrap()
            .0;
        assert_eq!(
            result.is_err(),
            matches!(change, "missing" | "refused"),
            "{change}: {result:?}"
        );
        assert_eq!(
            received, requests,
            "{change}: stale archive reused without observation"
        );
        let expected = if change == "digest" {
            &b"new vmux agent"[..]
        } else {
            &b"hello vmux lsp"[..]
        };
        assert_eq!(
            std::fs::read(fixture.directory.path().join("packages/agent/agent")).unwrap(),
            expected,
            "{change}"
        );
        if matches!(change, "missing" | "refused") {
            assert_eq!(
                std::fs::read(&receipt_path).unwrap(),
                committed_receipt,
                "{change}: failed artifact replacement changed committed receipt"
            );
        }
    }
}

#[test]
fn an_existing_node_runtime_publishes_the_pin_only_after_configuration_succeeds() {
    for refuse_config in [false, true] {
        let mut fixture = Fixture::binary("https://example.invalid/agent".into());
        fixture.app.add_plugins(ChecksumFixturePlugin);
        {
            let mut request = fixture
                .app
                .world_mut()
                .get_mut::<Request>(fixture.operation)
                .unwrap();
            request.agent.distribution = Distribution {
                binary: None,
                npx: Some(PackageDist {
                    package: "@acme/agent@1".into(),
                    args: vec!["--acp".into()],
                    env: Default::default(),
                }),
                uvx: None,
            };
            request.version = Some("2".into());
        }
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "darwin-arm64",
            ("macos", "x86_64") => "darwin-x64",
            ("linux", "aarch64") => "linux-arm64",
            ("linux", "x86_64") => "linux-x64",
            _ => panic!("native runtime fixture requires a supported host"),
        };
        let node = fixture
            .directory
            .path()
            .join("packages/node")
            .join(format!("node-v22.24.0-{target}"));
        std::fs::create_dir_all(node.join("bin")).unwrap();
        std::fs::create_dir_all(node.join("lib/node_modules/npm/bin")).unwrap();
        std::fs::write(node.join("bin/node"), b"native-node-fixture").unwrap();
        std::fs::write(
            node.join("lib/node_modules/npm/bin/npx-cli.js"),
            b"native-npx-fixture",
        )
        .unwrap();
        let store = PackageStore::at(fixture.directory.path());
        let name = PackageName::parse("agent").unwrap();
        store
            .write_receipt(
                &name,
                &Receipt {
                    name: name.clone(),
                    version: Some("1".into()),
                    source_id: "acp:agent".into(),
                    bin: Default::default(),
                },
            )
            .unwrap();
        if refuse_config {
            std::fs::create_dir(fixture.directory.path().join("npmrc")).unwrap();
        }
        fixture.finish();
        let current = store.read_receipt(&name).unwrap();
        let result = &fixture
            .app
            .world()
            .get::<Prepared>(fixture.operation)
            .unwrap()
            .0;
        if refuse_config {
            assert!(result.is_err());
            assert_eq!(current.version.as_deref(), Some("1"));
        } else {
            let launch = result.as_ref().unwrap();
            assert_eq!(current.version.as_deref(), Some("2"));
            assert!(
                launch
                    .args
                    .iter()
                    .any(|argument| argument == "@acme/agent@2")
            );
            assert!(!launch.package_added);
            assert!(fixture.directory.path().join("npmrc").is_file());
        }
        assert!(!fixture.directory.path().join("staging").exists());
        assert!(
            store
                .read_receipt(&PackageName::parse("other-agent").unwrap())
                .is_none()
        );
    }
}

#[test]
fn native_binary_preparation_verifies_and_activates_the_receipt_before_delivery() {
    for old_receipt in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let received = stream.read(&mut request).unwrap();
            assert!(received > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello vmux lsp").unwrap();
        });
        let mut fixture = Fixture::binary(format!("http://{address}/agent"));
        if old_receipt {
            let store = PackageStore::at(fixture.directory.path());
            let name = PackageName::parse("agent").unwrap();
            std::fs::create_dir_all(store.package_dir(&name)).unwrap();
            std::fs::write(store.package_dir(&name).join("agent"), b"legacy binary").unwrap();
            store
                .write_receipt(
                    &name,
                    &Receipt {
                        name: name.clone(),
                        version: Some("1".into()),
                        source_id: "acp:agent".into(),
                        bin: Default::default(),
                    },
                )
                .unwrap();
        }
        fixture.finish();
        server.join().unwrap();
        let root = fixture.directory.path().join("packages/agent");
        assert_eq!(
            std::fs::read(root.join("agent")).unwrap(),
            b"hello vmux lsp"
        );
        let receipt: Receipt =
            serde_json::from_slice(&std::fs::read(root.join("vmux-receipt.json")).unwrap())
                .unwrap();
        assert_eq!(receipt.version.as_deref(), Some("1"));
        let prepared = fixture
            .app
            .world()
            .get::<Prepared>(fixture.operation)
            .unwrap()
            .0
            .as_ref()
            .unwrap();
        assert_eq!(PathBuf::from(&prepared.command), root.join("agent"));
        assert_eq!(prepared.package_added, !old_receipt);
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<Staging>(fixture.operation)
                .is_none()
        );
    }
}

#[test]
fn canceled_download_keeps_its_staging_and_lease_until_native_io_drains() {
    for remove_owner in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (started, entered) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let received = stream.read(&mut request).unwrap();
            assert!(received > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n")
                .unwrap();
            started.send(()).unwrap();
            wait.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let _ = stream.write_all(b"hello vmux lsp");
        });
        let mut fixture = Fixture::binary(format!("http://{address}/agent"));
        let owner = fixture.app.world_mut().spawn_empty().id();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.operation)
            .insert(OperationTarget::new(owner));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            fixture.app.update();
            if entered.try_recv().is_ok() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "download did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let staging = fixture
            .app
            .world()
            .get::<Staging>(fixture.operation)
            .unwrap()
            .path
            .clone();
        let (native_release, native_wait) = std::sync::mpsc::channel();
        let (native_started, native_entered) = std::sync::mpsc::channel();
        fixture
            .app
            .add_plugins(BlockingTaskPlugin::<HeldOutcome>::default());
        let lease = fixture
            .app
            .world()
            .get::<Staging>(fixture.operation)
            .unwrap()
            .clone();
        let op = fixture.operation;
        let hold_rx = std::sync::Arc::new(std::sync::Mutex::new(native_wait));
        bevy_ecs::system::RunSystemOnce::run_system_once(
            fixture.app.world_mut(),
            move |mut submit: BlockingSubmit| {
                let lease = lease.clone();
                let started = native_started.clone();
                let hold_rx = std::sync::Arc::clone(&hold_rx);
                assert!(submit.spawn(op, Lane::Short, move || {
                    let _staging = lease;
                    started.send(()).unwrap();
                    hold_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                    HeldOutcome
                }));
            },
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            fixture.app.update();
            if native_entered.try_recv().is_ok() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "native hold did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let removal = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.acp.remove").unwrap(),
                OperationRetained,
                RemoveRequest {
                    store: PackageStore::at(fixture.directory.path()),
                    name: PackageName::parse("agent").unwrap(),
                },
            ))
            .id();
        fixture.app.update();
        assert!(fixture.app.world().get::<Lease>(removal).is_none());
        if remove_owner {
            fixture.app.world_mut().despawn(owner);
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.operation)
                .insert(OperationState::Canceled);
        }

        fixture.app.update();
        assert!(staging.exists());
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
        release.send(()).unwrap();
        native_release.send(()).unwrap();
        fixture.finish();
        server.join().unwrap();
        assert!(!staging.exists());
        assert!(!fixture.directory.path().join("packages/agent").exists());
        if remove_owner {
            assert!(fixture.app.world().get_entity(fixture.operation).is_err());
        } else {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<Prepared>(fixture.operation)
                    .unwrap()
                    .0
                    .is_err()
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<Lease>(fixture.operation)
                    .is_none()
            );
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while fixture.app.world().get::<Released>(removal).is_none() {
            fixture.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "queued removal did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(fixture.app.world().get::<Lease>(removal).is_none());
    }
}
