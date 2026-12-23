use std::sync::{Arc, mpsc};
use std::task::Wake;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::system::SystemState;
use vmux_api::extension::{ExtPinRequest, ExtUninstallRequest};
use vmux_ecs::{JobWake, Operation, OperationState};

use crate::core::{
    InstallRequest, LoadCompleted, LoadRequest, Root, Scope, WriteCompleted, WriteTaskRequest,
};
use crate::{Catalog, CorePlugin, Install, Loaded, Pin, Uninstall};

use super::jobs::{Executing, Queued};
use super::*;

struct HostWake(mpsc::Sender<()>);

impl Wake for HostWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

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
        FileStore::write(directory, &snapshot).unwrap();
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
        self.app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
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
        let mut catalog = SystemState::<Catalog>::new(self.app.world_mut());
        catalog
            .get(self.app.world())
            .unwrap()
            .snapshot(self.root)
            .unwrap()
    }
}

impl Host {
    const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn new(directory: &Path) -> Self {
        let (sender, wake) = mpsc::channel();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            CorePlugin,
            FilesystemPlugin,
        ))
        .insert_resource(JobWake(Arc::new(HostWake(sender)).into()));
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
        let mut state = SystemState::<Catalog>::new(self.app.world_mut());
        let ticket = state
            .get(self.app.world())
            .unwrap()
            .ticket(self.root)
            .unwrap()
            .clone();
        let operation = self
            .app
            .world_mut()
            .spawn((
                Operation::bundle("extension.install").unwrap().running(),
                InstallRequest {
                    ticket: ticket.clone(),
                    profile: "personal".into(),
                    id: entry.id.clone(),
                },
            ))
            .id();
        self.app.update();
        self.app.world_mut().write_message(MaterializeRequest::new(
            ticket,
            operation,
            Box::new(entry),
            source.to_path_buf(),
        ));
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

    fn hold_file_jobs(&mut self) -> (vmux_job::BlockingTask<()>, mpsc::Sender<()>) {
        self.app.insert_resource(vmux_job::BlockingRuntime::new(
            vmux_job::BlockingPool::new("test-extension-short", 1, 8),
            vmux_job::BlockingPool::new("test-extension-long", 1, 8),
            vmux_job::BlockingPool::new("test-extension-process", 1, 8),
        ));
        let (started, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let task = self
            .app
            .world()
            .resource::<vmux_job::BlockingRuntime>()
            .try_spawn(vmux_job::blocking::Lane::Short, None, move || {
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
    let directory = tempfile::tempdir().unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    host.app
        .world_mut()
        .resource_mut::<Messages<LoadCompleted>>()
        .drain()
        .for_each(drop);
    let mut catalog = SystemState::<Catalog>::new(host.app.world_mut());
    let ticket = catalog
        .get(host.app.world())
        .unwrap()
        .ticket(host.root)
        .unwrap()
        .clone();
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
        .spawn(Operation::bundle("extension.write").unwrap())
        .id();
    let (blocker, release) = host.hold_file_jobs();
    host.app.world_mut().write_message(WriteTaskRequest {
        ticket: ticket.clone(),
        operation,
        revision: 1,
        snapshot: next.clone(),
    });
    host.app.world_mut().write_message(LoadRequest(ticket));
    host.app.update();
    host.app.update();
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
        reads.extend(
            host.app
                .world_mut()
                .resource_mut::<Messages<LoadCompleted>>()
                .drain(),
        );
        writes.extend(
            host.app
                .world_mut()
                .resource_mut::<Messages<WriteCompleted>>()
                .drain(),
        );
    }
    assert_eq!(reads.len(), 1);
    assert!(reads.pop().unwrap().result.unwrap().entries.is_empty());
    assert_eq!(writes.len(), 1);
    assert!(writes.pop().unwrap().result.is_ok());
    assert_eq!(FileStore::read(directory.path()).unwrap(), next);
    drop(blocker);
}

#[test]
fn materialization_retains_source_ownership_until_io_completion() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let staging = directory.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    let temporary = Arc::new(tempfile::tempdir_in(&staging).unwrap());
    let temporary_path = temporary.path().to_path_buf();
    let source = temporary.path().join("unpacked");
    std::fs::create_dir_all(&source).unwrap();
    let manifest = r#"{"name":"Owned source","version":"1"}"#;
    std::fs::write(source.join("manifest.json"), manifest).unwrap();
    let entry = ExtEntry {
        id: Host::ID.into(),
        name: "Owned source".into(),
        version: "1".into(),
        source_hash: FileStore::source_hash(&source).unwrap(),
        ..Default::default()
    };
    let mut catalog = SystemState::<Catalog>::new(host.app.world_mut());
    let ticket = catalog
        .get(host.app.world())
        .unwrap()
        .ticket(host.root)
        .unwrap()
        .clone();
    let operation = host
        .app
        .world_mut()
        .spawn((
            Operation::bundle("extension.install").unwrap().running(),
            InstallRequest {
                ticket: ticket.clone(),
                profile: "personal".into(),
                id: Host::ID.into(),
            },
        ))
        .id();
    host.app.update();
    let (blocker, release) = host.hold_file_jobs();
    let mut request = MaterializeRequest::new(ticket, operation, Box::new(entry), source.clone());
    request._lifetime = Some(temporary);
    host.app.world_mut().write_message(request);
    host.app.update();
    host.app
        .world_mut()
        .resource_mut::<Messages<MaterializeRequest>>()
        .drain()
        .for_each(drop);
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
        if let Some(completion) = host
            .app
            .world_mut()
            .resource_mut::<Messages<MaterializeCompleted>>()
            .drain()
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
    let directory = tempfile::tempdir().unwrap();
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
        source_hash: FileStore::source_hash(&source).unwrap(),
        ..Default::default()
    };
    let staged = host.stage(&source, entry.clone());
    let entry = staged.result.unwrap();
    assert!(
        FileStore::read(directory.path())
            .unwrap()
            .entries
            .is_empty()
    );
    host.app
        .world_mut()
        .entity_mut(staged.operation)
        .insert(Install::prepared(
            staged.ticket,
            "personal".into(),
            entry.clone(),
        ));
    host.app.update();
    assert_eq!(
        host.complete(staged.operation),
        vmux_ecs::OperationState::Succeeded
    );
    let index = FileStore::read(directory.path()).unwrap();
    assert!(index.entries[0].installed_for("personal"));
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
    changed.source_hash = FileStore::source_hash(&source).unwrap();
    let refused = host.stage(&source, changed);
    assert!(refused.result.unwrap_err().contains("different source"));
    assert_eq!(
        std::fs::read(destination.join("manifest.json")).unwrap(),
        before
    );
    assert_eq!(FileStore::read(directory.path()).unwrap(), index);
}

#[test]
fn reseeding_the_same_store_compensates_an_older_write_before_becoming_clean() {
    let directory = tempfile::tempdir().unwrap();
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
    FileStore::write(directory.path(), &original).unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let operation = host.submit(Pin::bundle(
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    ));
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
    let mut catalog = SystemState::<Catalog>::new(host.app.world_mut());
    let snapshot = catalog
        .get(host.app.world())
        .unwrap()
        .snapshot(host.root)
        .unwrap();
    assert_eq!(FileStore::read(directory.path()).unwrap(), snapshot);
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
        let directory = tempfile::tempdir().unwrap();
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
        FileStore::write(directory.path(), &original).unwrap();
        let mut host = Host::new(directory.path());
        host.load();
        let (blocker, release) = host.hold_file_jobs();
        host.submit(Pin::bundle(
            host.ticket(),
            "personal".into(),
            ExtPinRequest {
                id: Host::ID.into(),
                pinned: true,
            },
        ));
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
        let mut catalog = SystemState::<Catalog>::new(host.app.world_mut());
        let snapshot = catalog
            .get(host.app.world())
            .unwrap()
            .snapshot(host.root)
            .unwrap();
        assert_eq!(FileStore::read(directory.path()).unwrap(), snapshot);
        assert_eq!(snapshot, original);
    }
}

#[test]
fn failed_compensation_stays_suspended_and_reseed_retries_after_io_recovers() {
    let directory = tempfile::tempdir().unwrap();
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
    let old = host.submit(Pin::bundle(
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    ));
    FileStore::write(directory.path(), &old.snapshot).unwrap();
    host.reseed(original.clone());
    let repair = host.write();
    host.finish(&old, Ok(()));
    let path = directory.path().join("index.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let failure = FileStore::write(directory.path(), &repair.snapshot);
    assert!(failure.is_err());
    host.finish(&repair, failure);
    for _ in 0..3 {
        host.app.update();
    }
    assert!(
        host.app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .is_none()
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
    FileStore::write(directory.path(), &old.snapshot).unwrap();
    assert!(FileStore::read(directory.path()).unwrap().entries[0].pinned_for("personal"));
    host.reseed(original.clone());
    let retry = host.write();
    let result = FileStore::write(directory.path(), &retry.snapshot);
    host.finish(&retry, result);
    let snapshot = host.snapshot();
    assert_eq!(FileStore::read(directory.path()).unwrap(), snapshot);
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
    let directory = tempfile::tempdir().unwrap();
    let source = format!(
        r#"{{"entries":[{{"id":"{}","name":"Legacy","version":"1","popup":null,"icon":null,"enabled":true,"permissions":["tabs"]}}]}}"#,
        Host::ID
    );
    std::fs::write(directory.path().join("index.json"), source).unwrap();
    let mut host = Host::new(directory.path());
    host.load();
    let snapshot = FileStore::read(directory.path()).unwrap();
    assert!(snapshot.entries[0].enabled_for("personal"));
    assert!(
        snapshot.entries[0]
            .grants_for("personal")
            .covers(&["tabs".into()], &[])
    );
    let operation = host.submit(Pin::bundle(
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    ));
    assert_eq!(host.complete(operation), OperationState::Succeeded);
    let snapshot = FileStore::read(directory.path()).unwrap();
    assert!(snapshot.entries[0].pinned_for("personal"));
    assert!(!snapshot.entries[0].installed_for("work"));
}

#[test]
fn deleting_one_association_preserves_another_profile_and_shared_package_files() {
    let directory = tempfile::tempdir().unwrap();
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
    let operation = host.submit(Uninstall::bundle(
        host.ticket(),
        "personal".into(),
        ExtUninstallRequest {
            id: Host::ID.into(),
        },
    ));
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
    let snapshot = FileStore::read(directory.path()).unwrap();
    assert!(snapshot.entries[0].installed_for("work"));
    assert!(!snapshot.entries[0].installed_for("personal"));
}

#[test]
fn failed_file_commit_keeps_current_state_and_retry_succeeds_after_io_recovers() {
    let directory = tempfile::tempdir().unwrap();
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
    let operation = host.submit(Pin::bundle(
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    ));
    assert_eq!(host.complete(operation), OperationState::Failed);
    let mut state = SystemState::<Catalog>::new(host.app.world_mut());
    assert!(
        !state
            .get(host.app.world())
            .unwrap()
            .snapshot(host.root)
            .unwrap()
            .entries[0]
            .pinned_for("personal")
    );
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, source).unwrap();
    let retry = host.submit(Pin::bundle(
        host.ticket(),
        "personal".into(),
        ExtPinRequest {
            id: Host::ID.into(),
            pinned: true,
        },
    ));
    assert_eq!(host.complete(retry), OperationState::Succeeded);
    assert!(FileStore::read(directory.path()).unwrap().entries[0].pinned_for("personal"));
}

#[test]
fn migrates_legacy_package_without_generated_files() {
    let root = tempfile::tempdir().unwrap();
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

    let migrated = FileStore::migrate_legacy_package(root.path(), Host::ID, "1", "").unwrap();
    assert_eq!(migrated, FileStore::source_dir(root.path(), Host::ID, "1"));
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(migrated.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["background"]["service_worker"], "background.js");
    assert!(!migrated.join("vmux_patch.js").exists());
    assert!(!migrated.join("vmux_shim.json").exists());
    assert_eq!(FileStore::source_hash(&migrated).unwrap().len(), 64);
    assert!(legacy.join("vmux_shim.json").exists());
}
