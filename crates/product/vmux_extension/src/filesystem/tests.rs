use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use bevy_app::App;
use vmux_api::extension::{ExtPinRequest, ExtUninstallRequest};
use vmux_ecs::{OperationBundle, OperationState};
use vmux_test::{Driver, JobWake, TempDir, TestCorePlugins};

use crate::core::{
    LoadCompleted, LoadRequest, PendingInstall, Root, Scope, WriteCompleted, WriteTaskRequest,
};
use crate::{CatalogSnapshot, CorePlugin, Loaded, PinBundle};

use super::jobs::{Executing, Queued};
use super::*;

struct Host {
    app: App,
    root: Entity,
    wake: mpsc::Receiver<()>,
}

struct ManualStore {
    app: App,
    root: Entity,
}

impl ManualStore {
    fn new(directory: &Path, snapshot: Index) -> Self {
        <()>::try_from(WriteIndex(FileStore(directory), &snapshot)).unwrap();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, CorePlugin));
        let root = app
            .world_mut()
            .spawn((Root(directory.to_path_buf()), crate::Seed(Ok(snapshot))))
            .id();
        app.update();
        Self { app, root }
    }

    fn ticket(&self) -> Ticket {
        self.app.world().get::<Scope>(self.root).unwrap().0.clone()
    }

    fn submit<B: Bundle>(&mut self, request: B) -> WriteTaskRequest {
        self.app.world_mut().spawn(request);
        self.app.update();
        self.write()
    }

    fn write(&mut self) -> WriteTaskRequest {
        Driver(&mut self.app)
            .drain_messages::<WriteTaskRequest>()
            .into_iter()
            .next()
            .unwrap()
    }

    fn finish(&mut self, request: &WriteTaskRequest, result: Result<(), String>) {
        self.app.world_mut().write_message(WriteCompleted {
            ticket: request.ticket.clone(),
            operation: request.operation,
            revision: request.revision,
            result,
        });
        self.app.update();
    }

    fn reseed(&mut self, snapshot: Index) {
        self.app
            .world_mut()
            .entity_mut(self.root)
            .insert(crate::Seed(Ok(snapshot)));
        self.app.update();
    }

    fn snapshot(&mut self) -> Index {
        self.app
            .world()
            .get::<CatalogSnapshot>(self.root)
            .unwrap()
            .index
            .clone()
            .unwrap()
    }
}

impl Host {
    const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn new(directory: &Path) -> Self {
        let (job_wake, wake) = JobWake::channel(64);
        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            vmux_job::JobsPlugin,
            CorePlugin,
            FilesystemPlugin,
        ))
        .insert_resource(job_wake);
        let root = app.world_mut().spawn(Root(directory.to_path_buf())).id();
        Self { app, root, wake }
    }

    fn load(&mut self) {
        self.app.update();
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.app.world().get::<Loaded>(self.root).is_none() {
            assert!(Instant::now() < deadline, "store load did not complete");
            self.wake.recv_timeout(Duration::from_secs(2)).unwrap();
            self.app.update();
        }
    }

    fn ticket(&self) -> Ticket {
        self.app.world().get::<Scope>(self.root).unwrap().0.clone()
    }

    fn submit<B: Bundle>(&mut self, request: B) -> Entity {
        let operation = self.app.world_mut().spawn(request).id();
        self.app.update();
        operation
    }

    fn complete(&mut self, operation: Entity) -> OperationState {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = self.app.world().get::<OperationState>(operation).unwrap();
            if matches!(
                state,
                OperationState::Succeeded | OperationState::Failed | OperationState::Canceled
            ) {
                return state.clone();
            }
            assert!(Instant::now() < deadline, "operation did not complete");
            self.wake.recv_timeout(Duration::from_secs(2)).unwrap();
            self.app.update();
        }
    }

    fn stage(&mut self, source: &Path, entry: ExtEntry) -> MaterializeCompleted {
        let ticket = self.ticket();
        let operation = self
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("extension.install")
                    .unwrap()
                    .running(),
                PendingInstall {
                    ticket: ticket.clone(),
                    profile: "personal".into(),
                    id: entry.id.clone(),
                },
            ))
            .id();
        self.app.update();
        self.app
            .world_mut()
            .write_message(MaterializeRequest::from((
                ticket,
                operation,
                Box::new(entry),
                source.to_path_buf(),
            )));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let result = self
                .app
                .world_mut()
                .resource_mut::<Messages<MaterializeCompleted>>()
                .drain()
                .next();
            if let Some(result) = result {
                return result;
            }
            assert!(
                Instant::now() < deadline,
                "materialization did not complete"
            );
            self.wake.recv_timeout(Duration::from_secs(2)).unwrap();
        }
    }

    fn hold_file_jobs(&mut self) -> (vmux_job::WorkerTask<()>, mpsc::Sender<()>) {
        self.app.insert_resource(vmux_job::WorkerRuntime::new(
            vmux_job::WorkerPool::new("test-extension-short", 1, 8),
            vmux_job::WorkerPool::new("test-extension-long", 1, 8),
            vmux_job::WorkerPool::new("test-extension-process", 1, 8),
        ));
        let (started, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let task = self
            .app
            .world()
            .resource::<vmux_job::WorkerRuntime>()
            .try_spawn(vmux_job::worker::Lane::Short, None, move || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        (task, release)
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let running = self
                .app
                .world_mut()
                .query_filtered::<Entity, Or<(With<Queued>, With<Executing>)>>()
                .iter(self.app.world())
                .next()
                .is_some();
            let dirty = self
                .app
                .world()
                .get::<crate::State>(self.root)
                .unwrap()
                .dirty
                .is_some();
            if !running && !dirty {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "replacement store did not settle"
            );
            self.wake.recv_timeout(Duration::from_secs(2)).unwrap();
            self.app.update();
        }
    }
}

#[test]
fn read_priority_and_directory_serialization_survive_distinct_job_types() {
    let directory = TempDir::new("vmux-ext-fs-prio").unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let _ = Driver(&mut host.app).drain_messages::<LoadCompleted>();
    let ticket = host.ticket();
    let mut next = Index::default();
    next.entries.push(ExtEntry {
        id: Host::ID.into(),
        name: "Queued write".into(),
        version: "1".into(),
        ..Default::default()
    });
    let operation = host
        .app
        .world_mut()
        .spawn(OperationBundle::try_new("extension.write").unwrap())
        .id();
    let (blocker, release) = host.hold_file_jobs();
    host.app.world_mut().write_message(WriteTaskRequest {
        ticket: ticket.clone(),
        operation,
        revision: 1,
        snapshot: next.clone(),
    });
    host.app.world_mut().write_message(LoadRequest(ticket));
    Driver(&mut host.app).update_n(2);
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    while reads.is_empty() || writes.is_empty() {
        assert!(
            Instant::now() < deadline,
            "typed file jobs did not complete"
        );
        host.wake.recv_timeout(Duration::from_secs(2)).unwrap();
        host.app.update();
        reads.extend(Driver(&mut host.app).drain_messages::<LoadCompleted>());
        writes.extend(Driver(&mut host.app).drain_messages::<WriteCompleted>());
    }
    assert_eq!(reads.len(), 1);
    assert!(reads.pop().unwrap().result.unwrap().entries.is_empty());
    assert_eq!(writes.len(), 1);
    assert!(writes.pop().unwrap().result.is_ok());
    assert_eq!(Index::try_from(FileStore(directory.path())).unwrap(), next);
    drop(blocker);
}

#[test]
fn materialization_retains_source_ownership_until_io_completion() {
    struct OwnedDir(PathBuf);

    impl Drop for OwnedDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let directory = TempDir::new("vmux-ext-fs-mat").unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let temporary_path = directory.create_dir("staging/owned").unwrap();
    let temporary = Arc::new(OwnedDir(temporary_path.clone()));
    let source = directory.create_dir("staging/owned/unpacked").unwrap();
    let manifest = r#"{"name":"Owned source","version":"1"}"#;
    directory
        .write_file("staging/owned/unpacked/manifest.json", manifest)
        .unwrap();
    let entry = ExtEntry {
        id: Host::ID.into(),
        name: "Owned source".into(),
        version: "1".into(),
        source_hash: String::try_from(SourceDigest(&source)).unwrap(),
        ..Default::default()
    };
    let ticket = host.ticket();
    let operation = host
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: ticket.clone(),
                profile: "personal".into(),
                id: Host::ID.into(),
            },
        ))
        .id();
    host.app.update();
    let (blocker, release) = host.hold_file_jobs();
    let mut request =
        MaterializeRequest::from((ticket, operation, Box::new(entry), source.clone()));
    request._lifetime = Some(temporary);
    host.app.world_mut().write_message(request);
    host.app.update();
    let _ = Driver(&mut host.app).drain_messages::<MaterializeRequest>();
    host.app.update();
    assert!(temporary_path.is_dir());
    assert_eq!(
        std::fs::read_to_string(source.join("manifest.json")).unwrap(),
        manifest
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let completion = loop {
        assert!(
            Instant::now() < deadline,
            "owned materialization did not complete"
        );
        host.wake.recv_timeout(Duration::from_secs(2)).unwrap();
        host.app.update();
        if let Some(completion) = Driver(&mut host.app)
            .drain_messages::<MaterializeCompleted>()
            .into_iter()
            .next()
        {
            break completion;
        }
    };
    assert!(completion.result.is_ok());
    assert!(!temporary_path.exists());
    let destination = directory
        .path()
        .join("packages")
        .join(Host::ID)
        .join("1/source/manifest.json");
    assert_eq!(std::fs::read_to_string(destination).unwrap(), manifest);
    drop(blocker);
}

#[test]
fn staged_source_is_immutable_and_catalog_commit_waits_for_index_io() {
    let directory = TempDir::new("vmux-ext-fs-immut").unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let source = directory.path().join("staging/first/unpacked");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("manifest.json"),
        r#"{"name":"Example","version":"1"}"#,
    )
    .unwrap();
    let entry = ExtEntry {
        id: Host::ID.into(),
        name: "Example".into(),
        version: "1".into(),
        source_hash: String::try_from(SourceDigest(&source)).unwrap(),
        ..Default::default()
    };
    let staged = host.stage(&source, entry.clone());
    let entry = staged.result.unwrap();
    assert!(
        Index::try_from(FileStore(directory.path()))
            .unwrap()
            .entries
            .is_empty()
    );
    host.app.world_mut().entity_mut(staged.operation).insert(
        crate::core::PreparedInstallBundle::from((staged.ticket, "personal".into(), entry.clone())),
    );
    host.app.update();
    assert_eq!(
        host.complete(staged.operation),
        vmux_ecs::OperationState::Succeeded
    );
    let index = Index::try_from(FileStore(directory.path())).unwrap();
    assert!(index.entries[0].profile_enabled.contains_key("personal"));
    let destination = directory
        .path()
        .join("packages")
        .join(Host::ID)
        .join("1/source");
    let before = std::fs::read(destination.join("manifest.json")).unwrap();
    let source = directory.path().join("staging/second/unpacked");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("manifest.json"),
        r#"{"name":"Changed","version":"1"}"#,
    )
    .unwrap();
    let mut changed = entry;
    changed.source_hash = String::try_from(SourceDigest(&source)).unwrap();
    let refused = host.stage(&source, changed);
    assert!(refused.result.unwrap_err().contains("different source"));
    assert_eq!(
        std::fs::read(destination.join("manifest.json")).unwrap(),
        before
    );
    assert_eq!(Index::try_from(FileStore(directory.path())).unwrap(), index);
}

#[test]
fn reseeding_the_same_store_compensates_an_older_write_before_becoming_clean() {
    let directory = TempDir::new("vmux-ext-fs-reseed").unwrap();
    let mut original = Index::default();
    let mut entry = ExtEntry {
        id: Host::ID.into(),
        name: "Example".into(),
        version: "1".into(),
        ..Default::default()
    };
    entry.profile_enabled.insert("personal".into(), false);
    entry.profile_pinned.insert("personal".into(), false);
    entry.approved_grants.insert(
        "personal".into(),
        crate::snapshot::ExtensionGrants::default(),
    );
    original.entries.push(entry);
    <()>::try_from(WriteIndex(FileStore(directory.path()), &original)).unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let operation = host.submit(PinBundle::from((
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    )));
    host.app
        .world_mut()
        .entity_mut(host.root)
        .insert(crate::Seed(Ok(original.clone())));
    host.app.update();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let running = host
            .app
            .world_mut()
            .query_filtered::<Entity, Or<(With<Queued>, With<Executing>)>>()
            .iter(host.app.world())
            .next()
            .is_some();
        let dirty = host
            .app
            .world()
            .get::<crate::State>(host.root)
            .unwrap()
            .dirty
            .is_some();
        if !running && !dirty {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "replacement store did not settle"
        );
        host.wake.recv_timeout(Duration::from_secs(2)).unwrap();
        host.app.update();
    }
    let snapshot = host
        .app
        .world()
        .get::<CatalogSnapshot>(host.root)
        .unwrap()
        .index
        .clone()
        .unwrap();
    assert_eq!(
        Index::try_from(FileStore(directory.path())).unwrap(),
        snapshot
    );
    assert_eq!(snapshot, original);
    assert_eq!(
        host.app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
}

#[cfg(unix)]
#[test]
fn repeated_seed_and_an_alias_preserve_repair_until_started_io_settles() {
    for alias in [false, true] {
        let directory = TempDir::new("vmux-ext-fs-alias").unwrap();
        let mut original = Index::default();
        let mut entry = ExtEntry {
            id: Host::ID.into(),
            name: "Example".into(),
            version: "1".into(),
            ..Default::default()
        };
        entry.profile_enabled.insert("personal".into(), false);
        entry.profile_pinned.insert("personal".into(), false);
        entry.approved_grants.insert(
            "personal".into(),
            crate::snapshot::ExtensionGrants::default(),
        );
        original.entries.push(entry);
        <()>::try_from(WriteIndex(FileStore(directory.path()), &original)).unwrap();
        let mut host = Host::new(directory.path());
        host.load();
        let (blocker, release) = host.hold_file_jobs();
        host.submit(PinBundle::from((
            host.ticket(),
            "personal".into(),
            ExtPinRequest {
                id: Host::ID.into(),
                pinned: true,
            },
        )));
        if alias {
            let path = directory.path().join("alias");
            std::os::unix::fs::symlink(directory.path(), &path).unwrap();
            host.app
                .world_mut()
                .entity_mut(host.root)
                .insert(Root(path));
        }
        host.app
            .world_mut()
            .entity_mut(host.root)
            .insert(crate::Seed(Err("temporary read failure".into())));
        host.app.update();
        host.app
            .world_mut()
            .entity_mut(host.root)
            .insert(crate::Seed(Ok(original.clone())));
        host.app.update();
        release.send(()).unwrap();
        host.settle();
        drop(blocker);
        let snapshot = host
            .app
            .world()
            .get::<CatalogSnapshot>(host.root)
            .unwrap()
            .index
            .clone()
            .unwrap();
        assert_eq!(
            Index::try_from(FileStore(directory.path())).unwrap(),
            snapshot
        );
        assert_eq!(snapshot, original);
    }
}

#[test]
fn failed_compensation_stays_suspended_and_reseed_retries_after_io_recovers() {
    let directory = TempDir::new("vmux-ext-fs-comp").unwrap();
    let mut original = Index::default();
    let mut entry = ExtEntry {
        id: Host::ID.into(),
        name: "Example".into(),
        version: "1".into(),
        ..Default::default()
    };
    entry.profile_enabled.insert("personal".into(), false);
    entry.profile_pinned.insert("personal".into(), false);
    entry.approved_grants.insert(
        "personal".into(),
        crate::snapshot::ExtensionGrants::default(),
    );
    original.entries.push(entry);
    let mut host = ManualStore::new(directory.path(), original.clone());
    let old = host.submit(PinBundle::from((
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    )));
    <()>::try_from(WriteIndex(FileStore(directory.path()), &old.snapshot)).unwrap();
    host.reseed(original.clone());
    let repair = host.write();
    host.finish(&old, Ok(()));
    let path = directory.path().join("index.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let failure = <()>::try_from(WriteIndex(FileStore(directory.path()), &repair.snapshot));
    assert!(failure.is_err());
    host.finish(&repair, failure);
    Driver(&mut host.app).update_n(3);
    assert!(
        Driver(&mut host.app)
            .drain_messages::<WriteTaskRequest>()
            .is_empty()
    );
    assert!(
        host.app
            .world()
            .get::<crate::State>(host.root)
            .unwrap()
            .dirty
            .is_some()
    );
    std::fs::remove_dir(&path).unwrap();
    <()>::try_from(WriteIndex(FileStore(directory.path()), &old.snapshot)).unwrap();
    assert!(
        Index::try_from(FileStore(directory.path()))
            .unwrap()
            .entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    host.reseed(original.clone());
    let retry = host.write();
    let result = <()>::try_from(WriteIndex(FileStore(directory.path()), &retry.snapshot));
    host.finish(&retry, result);
    let snapshot = host.snapshot();
    assert_eq!(
        Index::try_from(FileStore(directory.path())).unwrap(),
        snapshot
    );
    assert_eq!(snapshot, original);
    assert!(
        host.app
            .world()
            .get::<crate::State>(host.root)
            .unwrap()
            .dirty
            .is_none()
    );
}

#[test]
fn legacy_index_restores_and_atomic_io_commits_the_selected_profile() {
    let directory = TempDir::new("vmux-ext-fs-legacy").unwrap();
    let source = format!(
        r#"{{"entries":[{{"id":"{}","name":"Legacy","version":"1","popup":null,"icon":null,"enabled":true,"permissions":["tabs"]}}]}}"#,
        Host::ID
    );
    std::fs::write(directory.path().join("index.json"), source).unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let snapshot = Index::try_from(FileStore(directory.path())).unwrap();
    assert!(
        snapshot.entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        crate::snapshot::GrantsCovered::from((
            &snapshot.entries[0]
                .approved_grants
                .get("personal")
                .cloned()
                .unwrap_or_default(),
            &["tabs".into()][..],
            &[][..],
        ))
        .0
    );
    let operation = host.submit(PinBundle::from((
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    )));
    assert_eq!(host.complete(operation), OperationState::Succeeded);
    let snapshot = Index::try_from(FileStore(directory.path())).unwrap();
    assert!(
        snapshot.entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(!snapshot.entries[0].profile_enabled.contains_key("work"));
}

#[test]
fn deleting_one_association_preserves_another_profile_and_shared_package_files() {
    let directory = TempDir::new("vmux-ext-fs-delete").unwrap();
    let source = format!(
        r#"{{"version":3,"entries":[{{"id":"{}","name":"Shared","version":"1","popup":null,"icon":null,"enabled":false,"profile_enabled":{{"personal":false,"work":false}}}}]}}"#,
        Host::ID
    );
    std::fs::write(directory.path().join("index.json"), source).unwrap();
    let personal = directory.path().join("runtime/personal").join(Host::ID);
    let work = directory.path().join("runtime/work").join(Host::ID);
    let package = directory.path().join("packages").join(Host::ID);
    for path in [&personal, &work, &package] {
        std::fs::create_dir_all(path).unwrap();
    }
    let mut host = Host::new(directory.path());
    host.load();
    let operation = host.submit(crate::UninstallBundle::from((
        host.ticket(),
        "personal".into(),
        ExtUninstallRequest {
            id: Host::ID.into(),
        },
    )));
    assert_eq!(host.complete(operation), OperationState::Succeeded);
    let deadline = Instant::now() + Duration::from_secs(5);
    while personal.exists() {
        assert!(
            Instant::now() < deadline,
            "runtime cleanup did not complete"
        );
        host.wake.recv_timeout(Duration::from_secs(2)).unwrap();
        host.app.update();
    }
    assert!(work.exists());
    assert!(package.exists());
    let snapshot = Index::try_from(FileStore(directory.path())).unwrap();
    assert!(snapshot.entries[0].profile_enabled.contains_key("work"));
    assert!(!snapshot.entries[0].profile_enabled.contains_key("personal"));
}

#[test]
fn failed_file_commit_keeps_current_state_and_retry_succeeds_after_io_recovers() {
    let directory = TempDir::new("vmux-ext-fs-retry").unwrap();
    let path = directory.path().join("index.json");
    let source = format!(
        r#"{{"version":3,"entries":[{{"id":"{}","name":"Shared","version":"1","popup":null,"icon":null,"enabled":false,"profile_enabled":{{"personal":false}}}}]}}"#,
        Host::ID
    );
    std::fs::write(&path, &source).unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let operation = host.submit(PinBundle::from((
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    )));
    assert_eq!(host.complete(operation), OperationState::Failed);
    assert!(
        !host
            .app
            .world()
            .get::<CatalogSnapshot>(host.root)
            .unwrap()
            .index
            .as_ref()
            .unwrap()
            .entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, source).unwrap();
    let retry = host.submit(PinBundle::from((
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    )));
    assert_eq!(host.complete(retry), OperationState::Succeeded);
    assert!(
        Index::try_from(FileStore(directory.path()))
            .unwrap()
            .entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
}

#[test]
fn migrates_legacy_package_without_generated_files() {
    let root = TempDir::new("vmux-ext-fs-migrate").unwrap();
    let legacy = root.path().join(Host::ID);
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(
        legacy.join("manifest.json"),
        serde_json::json!({
            "manifest_version": 3,
            "name": "test",
            "version": "1",
            "background": { "service_worker": "vmux_sw_deadbeef.js" },
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(legacy.join("background.js"), "original").unwrap();
    std::fs::write(legacy.join("vmux_patch.js"), "patch").unwrap();
    std::fs::write(legacy.join("vmux_sw_deadbeef.js"), "loader").unwrap();
    std::fs::write(
        legacy.join("vmux_shim.json"),
        serde_json::json!({
            "original": "background.js",
            "loader": "vmux_sw_deadbeef.js",
        })
        .to_string(),
    )
    .unwrap();

    let migrated = PathBuf::try_from(LegacyPackageMigration {
        root: root.path(),
        id: Host::ID,
        version: "1",
        expected_source_hash: "",
    })
    .unwrap();
    assert_eq!(
        migrated,
        PathBuf::from(SourceDir(root.path(), Host::ID, "1"))
    );
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(migrated.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["background"]["service_worker"], "background.js");
    assert!(!migrated.join("vmux_patch.js").exists());
    assert!(!migrated.join("vmux_shim.json").exists());
    assert_eq!(String::try_from(SourceDigest(&migrated)).unwrap().len(), 64);
    assert!(legacy.join("vmux_shim.json").exists());
}
