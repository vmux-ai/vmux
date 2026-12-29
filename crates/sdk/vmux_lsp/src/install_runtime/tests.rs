use super::*;
use crate::catalog::Package;
use crate::store::{ManagedBinPath, PackageLayout, StoredReceipt};
use crate::target::PlatformTarget;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Add, Commands, Entity, On, Query, Res, Resource, With};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::{BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, JobWake, Lane};
use vmux_os::installer::http::Get;
use vmux_os::installer::temporary::TemporaryDirectory;
use vmux_test::{JobWake as TestJobWake, TempDir};
use vmux_tool::io::Execute;

#[derive(Resource)]
struct MetadataEndpoint(String);

struct MetadataFixturePlugin;

impl Plugin for MetadataFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_os::installer::http::ArtifactHttpPlugin)
            .add_observer(metadata_endpoint);
    }
}

fn metadata_endpoint(
    trigger: On<Add<Get>>,
    requests: Query<&Get, With<Resolving>>,
    endpoint: Res<MetadataEndpoint>,
    mut commands: Commands,
) {
    if let Ok(request) = requests.get(trigger.event_target()) {
        let mut request = request.clone();
        request.url = endpoint.0.clone();
        request.authorization = None;
        commands.entity(trigger.event_target()).insert(request);
    }
}

struct NativeServer {
    stop: Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for NativeServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.worker.take().unwrap().join().unwrap();
    }
}

impl NativeServer {
    fn new(metadata: Vec<u8>, archive: Vec<u8>, listener: TcpListener) -> Self {
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = std::thread::spawn(move || {
            while !stopping.load(std::sync::atomic::Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = [0; 2048];
                let count = stream.read(&mut request).unwrap();
                let body = if request[..count].starts_with(b"GET /release ") {
                    &metadata
                } else {
                    &archive
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        Self {
            stop,
            worker: Some(worker),
        }
    }
}

struct Fixture {
    app: App,
    directory: TempDir,
    store: PackageStore,
    operation: Entity,
    events: mpsc::Receiver<()>,
    _server: NativeServer,
}

impl Fixture {
    fn new(failure: &str) -> Self {
        let binary = b"#!/bin/sh\nprintf lsp-installed";
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(binary).unwrap();
        let archive = encoder.finish().unwrap();
        let digest = format!("{:x}", Sha256::digest(&archive));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut metadata = serde_json::json!({
            "assets": [{
                "name": "server.gz",
                "size": archive.len(),
                "digest": format!("sha256:{digest}"),
                "browser_download_url": format!("http://{address}/server.gz"),
            }]
        });
        if failure == "missing-digest" {
            metadata["assets"][0]
                .as_object_mut()
                .unwrap()
                .remove("digest");
        }
        if failure == "archive-digest" {
            metadata["assets"][0]["digest"] =
                serde_json::json!(format!("sha256:{}", "0".repeat(64)));
        }
        let server = NativeServer::new(serde_json::to_vec(&metadata).unwrap(), archive, listener);
        let directory = TempDir::new("vmux-ed-lsp-install").unwrap();
        let store = PackageStore::from(directory.path());
        let package = Package {
            name: PackageName::try_from("server").unwrap(),
            description: String::new(),
            languages: Vec::new(),
            categories: Vec::new(),
            source_id: "pkg:github/acme/server@1.2.3".into(),
            assets: vec![Asset {
                target: PlatformTarget::current().as_str().into(),
                file: PackagePath::try_from("server.gz").unwrap(),
                bin: Some(PackagePath::try_from("server-bin").unwrap()),
                sha256: if failure == "catalog-digest" {
                    Some(Sha256Digest::try_from("0".repeat(64).as_str()).unwrap())
                } else {
                    None
                },
            }],
            bin: BTreeMap::from([(
                PackageName::try_from("server").unwrap(),
                "{{source.asset.file}}".into(),
            )]),
        };
        let mut app = App::new();
        let (job_wake, events) = TestJobWake::channel(256);
        app.insert_resource(job_wake)
            .insert_resource(MetadataEndpoint(format!("http://{address}/release")))
            .add_plugins((
                vmux_job::JobsPlugin,
                vmux_tool::io::ObservationIoPlugin,
                InstallPlugin,
                MetadataFixturePlugin,
            ));
        let package = app.world_mut().spawn(package).id();
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("lsp.install.fixture").unwrap(),
                OperationRetained,
                PendingInstall {
                    package,
                    store: store.clone(),
                },
            ))
            .id();
        Self {
            app,
            directory,
            store,
            operation,
            events,
            _server: server,
        }
    }

    fn finish(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        self.app.update();
        while self.app.world().get::<Released>(self.operation).is_none() {
            self.events
                .recv_timeout(Duration::from_secs(2))
                .expect("LSP installer must wake without periodic input");
            self.app.update();
            assert!(Instant::now() < deadline, "LSP install did not drain");
        }
    }
}

#[derive(Component)]
struct HeldOutcome;

#[derive(Resource)]
struct HoldInput {
    started: mpsc::SyncSender<()>,
    release: Arc<Mutex<mpsc::Receiver<()>>>,
}

struct HoldPlugin;

impl Plugin for HoldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<HeldOutcome>::default())
            .add_observer(hold);
    }
}

fn hold(
    trigger: On<Add<TemporaryDirectory>>,
    owners: Query<&TemporaryDirectory, With<PendingInstall>>,
    input: Res<HoldInput>,
    mut commands: Commands,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
) {
    if let Ok(staging) = owners.get(trigger.event_target()) {
        let staging = staging.clone();
        let started = input.started.clone();
        let release = input.release.clone();
        let entity = commands
            .spawn((
                OperationBundle::try_new("lsp.held.fixture")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(trigger.event_target()),
            ))
            .id();
        let _ = BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let _staging = staging;
                started.send(()).unwrap();
                release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
                HeldOutcome
            },
        ))
        .0;
    }
}

#[test]
fn package_installs_through_native_io_activation_linking_and_cleanup_without_periodic_input() {
    let mut fixture = Fixture::new("");
    fixture.finish();
    assert!(
        fixture
            .app
            .world()
            .get::<Completed>(fixture.operation)
            .unwrap()
            .0
            .is_ok()
    );
    let name = PackageName::try_from("server").unwrap();
    let command = ManagedBinPath::from((&fixture.store, &name)).0.unwrap();
    let output = std::process::Command::new(command).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"lsp-installed");
    let receipt = StoredReceipt::from((&fixture.store, &name)).0.unwrap();
    assert_eq!(receipt.version.as_deref(), Some("1.2.3"));
    assert_eq!(AsRef::<str>::as_ref(&receipt.bin[&name]), "server-bin");
    assert_eq!(
        std::fs::read_dir(PackageLayout::from(&fixture.store).staging_dir)
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn missing_or_disagreeing_digests_preserve_the_previous_installation() {
    for failure in ["missing-digest", "catalog-digest", "archive-digest"] {
        let mut fixture = Fixture::new(failure);
        let previous = fixture.directory.path().join("packages/server");
        std::fs::create_dir_all(&previous).unwrap();
        std::fs::write(previous.join("sentinel"), b"previous installation").unwrap();
        fixture.finish();
        assert!(
            fixture
                .app
                .world()
                .get::<Completed>(fixture.operation)
                .unwrap()
                .0
                .is_err(),
            "{failure}"
        );
        assert_eq!(
            std::fs::read(previous.join("sentinel")).unwrap(),
            b"previous installation",
            "{failure}"
        );
        let layout = PackageLayout::from(&fixture.store);
        assert!(!layout.bin_dir.join("server").exists());
        assert_eq!(std::fs::read_dir(&layout.staging_dir).unwrap().count(), 0);
    }
}

#[test]
fn cancellation_retains_temporary_and_lease_until_native_holders_drain() {
    for interruption in ["cancel", "bin", "asset"] {
        let mut fixture = Fixture::new("");
        let (started, native_started) = mpsc::sync_channel(1);
        let (release, released) = mpsc::channel();
        fixture
            .app
            .insert_resource(HoldInput {
                started,
                release: Arc::new(Mutex::new(released)),
            })
            .add_plugins(HoldPlugin);
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture
            .app
            .world()
            .get::<TemporaryDirectory>(fixture.operation)
            .is_none()
        {
            fixture.app.update();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        fixture.app.update();
        native_started.recv_timeout(Duration::from_secs(2)).unwrap();
        let path = fixture
            .app
            .world()
            .get::<TemporaryDirectory>(fixture.operation)
            .unwrap()
            .path
            .clone();
        if interruption == "cancel" {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.operation)
                .insert(OperationState::Canceled);
        } else {
            let package = fixture
                .app
                .world()
                .get::<PendingInstall>(fixture.operation)
                .unwrap()
                .package;
            let mut package = fixture.app.world_mut().get_mut::<Package>(package).unwrap();
            if interruption == "bin" {
                package.bin.insert(
                    PackageName::try_from("server").unwrap(),
                    "unexpected-command".into(),
                );
            } else {
                package.assets[0].sha256 =
                    Some(Sha256Digest::try_from("0".repeat(64).as_str()).unwrap());
            }
        }
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<OperationState>(fixture.operation),
            Some(&OperationState::Canceled),
            "{interruption}"
        );
        assert!(path.exists());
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
                .get::<Lease>(fixture.operation)
                .is_some()
        );
        release.send(()).unwrap();
        fixture.finish();
        assert!(!path.exists());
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
                .get::<Completed>(fixture.operation)
                .unwrap()
                .0
                .is_err()
        );
    }
}

#[derive(Resource)]
struct ToolchainEndpoint {
    program: std::path::PathBuf,
    records: std::path::PathBuf,
}

struct ToolchainFixturePlugin;

impl Plugin for ToolchainFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_tool::io::ProcessIoPlugin)
            .add_observer(toolchain_endpoint);
    }
}

fn toolchain_endpoint(
    trigger: On<Add<Execute>>,
    requests: Query<&Execute, With<Toolchain>>,
    endpoint: Res<ToolchainEndpoint>,
    mut commands: Commands,
) {
    let Ok(request) = requests.get(trigger.event_target()) else {
        return;
    };
    let mut request = request.clone();
    if matches!(request.program.as_str(), "npm" | "cargo" | "go" | "python3") {
        request.program = endpoint.program.to_string_lossy().into_owned();
    }
    request.environment.push((
        "VMUX_FIXTURE_RECORD".into(),
        endpoint.records.to_string_lossy().into_owned(),
    ));
    commands.entity(trigger.event_target()).insert(request);
}

impl Fixture {
    fn toolchain(kind: &str) -> Self {
        let mut fixture = Self::new("");
        let source = fixture
            .app
            .world()
            .get::<PendingInstall>(fixture.operation)
            .unwrap()
            .package;
        fixture
            .app
            .world_mut()
            .get_mut::<Package>(source)
            .unwrap()
            .source_id = format!("pkg:{kind}/server@1.2.3");
        let program = fixture.directory.path().join(kind);
        let records = fixture.directory.path().join("invocations.jsonl");
        std::fs::write(
            &program,
            r##"#!/usr/bin/env python3
import json, os, pathlib, shutil, sys
records = pathlib.Path(os.environ["VMUX_FIXTURE_RECORD"])
with records.open("a") as output:
    output.write(json.dumps({"argv": sys.argv[1:], "gobin": os.environ.get("GOBIN")}) + "\n")
kind = pathlib.Path(sys.argv[0]).name
if kind == "npm":
    root = pathlib.Path(sys.argv[sys.argv.index("--prefix") + 1]) / "node_modules/.bin"
elif kind == "cargo":
    root = pathlib.Path(sys.argv[sys.argv.index("--root") + 1]) / "bin"
elif kind == "golang":
    root = pathlib.Path(os.environ["GOBIN"])
elif kind == "pypi":
    root = pathlib.Path(sys.argv[-1]) / "bin"
    root.mkdir(parents=True)
    shutil.copyfile(sys.argv[0], root / "pip")
    (root / "pip").chmod(0o755)
    sys.exit(0)
elif kind == "pip":
    root = pathlib.Path(sys.argv[0]).parent
    if records.with_suffix(".fail").exists():
        sys.exit(7)
else:
    sys.exit(9)
root.mkdir(parents=True, exist_ok=True)
(root / "server").write_text("#!/bin/sh\nprintf toolchain-installed")
"##,
        )
        .unwrap();
        #[cfg(unix)]
        {
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        fixture
            .app
            .insert_resource(ToolchainEndpoint { program, records })
            .add_plugins(ToolchainFixturePlugin);
        fixture
    }
}

#[test]
fn native_toolchain_invocations_preserve_arguments_environment_and_pypi_order() {
    for kind in ["npm", "cargo", "golang", "pypi"] {
        let mut fixture = Fixture::toolchain(kind);
        fixture.finish();
        let result = &fixture
            .app
            .world()
            .get::<Completed>(fixture.operation)
            .unwrap()
            .0;
        assert!(result.is_ok(), "{kind}: {result:?}");
        let records =
            std::fs::read_to_string(fixture.directory.path().join("invocations.jsonl")).unwrap();
        let records: Vec<serde_json::Value> = records
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let args = records[0]["argv"].as_array().unwrap();
        match kind {
            "npm" => {
                assert_eq!(args[0], "install");
                assert_eq!(args[1], "--prefix");
                assert!(args[2].as_str().unwrap().ends_with("/package"));
                assert_eq!(args[3], "--");
                assert_eq!(args[4], "server@1.2.3");
            }
            "cargo" => {
                assert_eq!(args[0], "install");
                assert_eq!(args[1], "--root");
                assert!(args[2].as_str().unwrap().ends_with("/package"));
                assert_eq!(
                    &args[3..],
                    [
                        serde_json::json!("--version"),
                        serde_json::json!("1.2.3"),
                        serde_json::json!("--"),
                        serde_json::json!("server")
                    ]
                );
            }
            "golang" => {
                assert_eq!(
                    args,
                    &[
                        serde_json::json!("install"),
                        serde_json::json!("server@1.2.3")
                    ]
                );
                assert!(
                    records[0]["gobin"]
                        .as_str()
                        .unwrap()
                        .ends_with("/package/bin")
                );
            }
            "pypi" => {
                assert_eq!(records.len(), 2);
                assert_eq!(
                    &args[..2],
                    [serde_json::json!("-m"), serde_json::json!("venv")]
                );
                assert_eq!(
                    records[1]["argv"],
                    serde_json::json!(["install", "--", "server==1.2.3"])
                );
            }
            _ => unreachable!(),
        }
        let binary =
            ManagedBinPath::from((&fixture.store, &PackageName::try_from("server").unwrap()))
                .0
                .unwrap();
        let output = std::process::Command::new(binary).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"toolchain-installed");
        assert_eq!(
            std::fs::read_dir(PackageLayout::from(&fixture.store).staging_dir)
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn a_failed_second_pypi_command_preserves_the_previous_package() {
    let mut fixture = Fixture::toolchain("pypi");
    std::fs::write(fixture.directory.path().join("invocations.fail"), "").unwrap();
    let previous = fixture.directory.path().join("packages/server");
    std::fs::create_dir_all(&previous).unwrap();
    std::fs::write(previous.join("sentinel"), b"previous installation").unwrap();
    fixture.finish();
    assert!(
        fixture
            .app
            .world()
            .get::<Completed>(fixture.operation)
            .unwrap()
            .0
            .is_err()
    );
    assert_eq!(
        std::fs::read(previous.join("sentinel")).unwrap(),
        b"previous installation"
    );
    assert!(
        !PackageLayout::from(&fixture.store)
            .bin_dir
            .join("server")
            .exists()
    );
}
