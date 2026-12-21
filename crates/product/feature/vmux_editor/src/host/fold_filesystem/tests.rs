use std::path::Path;
use std::sync::{Arc, mpsc};
use std::task::Wake;
use std::time::Duration;

use vmux_job::blocking::BlockingPool;

use super::*;
use crate::host::fold_preferences::{
    Collapsed, FoldPlugin, Loaded, Mutation, State, UpdateRequest,
};

struct HostWake(mpsc::Sender<()>);

impl Wake for HostWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

struct HostFixture {
    app: App,
    root: Entity,
    wake: mpsc::Receiver<()>,
}

impl HostFixture {
    fn new(path: &Path) -> Self {
        let (sender, wake) = mpsc::channel();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, FoldPlugin, FilesystemPlugin))
            .insert_resource(FileWake(Arc::new(HostWake(sender)).into()));
        let root = app.world_mut().spawn(Root(path.to_path_buf())).id();
        Self { app, root, wake }
    }

    fn awakened_frame(&mut self) {
        self.wake.recv_timeout(Duration::from_secs(5)).unwrap();
        self.app.update();
    }
}

#[test]
fn legacy_snapshot_restores_and_commits_on_the_frame_awakened_by_io() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    std::fs::write(&path, r#"(files:{"/files/shared.rs":[7,2,7]})"#).unwrap();
    let mut host = HostFixture::new(&path);
    host.app.update();
    host.awakened_frame();
    assert!(host.app.world().get::<Loaded>(host.root).is_some());
    let ticket = host.app.world().get::<Scope>(host.root).unwrap().0.clone();
    host.app.world_mut().write_message(UpdateRequest {
        ticket,
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [9, 3].into(),
            expand: [2, 7].into(),
        },
    });
    host.app.update();
    host.awakened_frame();
    assert!(
        vmux_ecs::store::StateOps(host.app.world().get::<State>(host.root).unwrap())
            .loaded()
            .is_some()
    );
    assert_eq!(
        FileStore::read(&path).unwrap().files["/files/shared.rs"],
        [3, 9]
    );
}

#[test]
fn malformed_legacy_data_is_reported_without_replacing_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    let source = "not a fold snapshot";
    std::fs::write(&path, source).unwrap();
    let mut host = HostFixture::new(&path);
    host.app.update();
    host.awakened_frame();
    let state = host.app.world().get::<State>(host.root).unwrap();
    assert_eq!(
        vmux_ecs::store::StateOps(state).phase(),
        crate::host::fold_preferences::Phase::Failed
    );
    assert!(vmux_ecs::store::StateOps(state).error().is_some());
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn replacement_owner_waits_for_started_old_io_before_reading_its_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    let mut host = HostFixture::new(&path);
    host.app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("fold-replacement", 1, 1),
        BlockingPool::new("fold-long", 0, 0),
        BlockingPool::new("fold-process", 0, 0),
    ));
    host.app.update();
    host.awakened_frame();
    let ticket = host.app.world().get::<Scope>(host.root).unwrap().0.clone();
    let (started, running) = mpsc::sync_channel(1);
    let (release, blocked) = mpsc::sync_channel(1);
    let blocker = BlockingRuntimeOps(host.app.world().resource::<BlockingRuntime>())
        .try_spawn(Lane::Short, None, move || {
            started.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        })
        .unwrap();
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    host.app.world_mut().write_message(UpdateRequest {
        ticket,
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [17].into(),
            expand: Default::default(),
        },
    });
    host.app.update();
    host.app.world_mut().despawn(host.root);
    let replacement = host.app.world_mut().spawn(Root(path.clone())).id();
    host.app.update();
    assert!(host.app.world().get::<Loaded>(replacement).is_none());
    assert!(!path.exists());
    release.send(()).unwrap();
    host.awakened_frame();
    host.awakened_frame();
    assert!(host.app.world().get::<Loaded>(replacement).is_some());
    let mut records = host.app.world_mut().query::<(&Collapsed, &ChildOf)>();
    assert!(
        records
            .iter(host.app.world())
            .any(|(collapsed, parent)| parent.parent() == replacement
                && collapsed.0 == [17].into())
    );
    assert_eq!(
        FileStore::read(&path).unwrap().files["/files/shared.rs"],
        [17]
    );
    drop(blocker);
}

#[test]
fn saturated_native_queue_wakes_and_retries_pending_load() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    std::fs::write(&path, r#"(files:{"/files/shared.rs":[23]})"#).unwrap();
    let runtime = BlockingRuntime::new(
        BlockingPool::new("fold-queue", 1, 1),
        BlockingPool::new("fold-long", 0, 0),
        BlockingPool::new("fold-process", 0, 0),
    );
    let (started, running) = mpsc::sync_channel(1);
    let (release, blocked) = mpsc::sync_channel(1);
    let first = BlockingRuntimeOps(&runtime)
        .try_spawn(Lane::Short, None, move || {
            started.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        })
        .unwrap();
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = BlockingRuntimeOps(&runtime)
        .try_spawn(Lane::Short, None, || ())
        .unwrap();
    let mut host = HostFixture::new(&path);
    host.app.insert_resource(runtime);
    host.app.update();
    assert!(host.app.world().get::<Loaded>(host.root).is_none());
    release.send(()).unwrap();
    host.awakened_frame();
    host.awakened_frame();
    assert!(host.app.world().get::<Loaded>(host.root).is_some());
    let mut records = host.app.world_mut().query::<(&Collapsed, &ChildOf)>();
    assert!(
        records.iter(host.app.world()).any(|(collapsed, parent)| {
            parent.parent() == host.root && collapsed.0 == [23].into()
        })
    );
    drop((first, second));
}

#[test]
fn queued_save_for_retired_owner_cannot_overwrite_replacement_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    std::fs::write(&path, r#"(files:{"/files/shared.rs":[7]})"#).unwrap();
    let mut host = HostFixture::new(&path);
    host.app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("fold-stale", 1, 1),
        BlockingPool::new("fold-long", 0, 0),
        BlockingPool::new("fold-process", 0, 0),
    ));
    host.app.update();
    host.awakened_frame();
    let (started, running) = mpsc::sync_channel(1);
    let (release, blocked) = mpsc::sync_channel(1);
    let runtime = host.app.world().resource::<BlockingRuntime>();
    let first = BlockingRuntimeOps(runtime)
        .try_spawn(Lane::Short, None, move || {
            started.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        })
        .unwrap();
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = BlockingRuntimeOps(runtime)
        .try_spawn(Lane::Short, None, || ())
        .unwrap();
    let ticket = host.app.world().get::<Scope>(host.root).unwrap().0.clone();
    host.app.world_mut().write_message(UpdateRequest {
        ticket,
        file: FileId("/files/shared.rs".into()),
        mutation: Mutation {
            collapse: [17].into(),
            expand: [7].into(),
        },
    });
    host.app.update();
    host.app.world_mut().despawn(host.root);
    let replacement = host.app.world_mut().spawn(Root(path.clone())).id();
    host.app.update();
    assert!(host.app.world().get::<Loaded>(replacement).is_none());
    release.send(()).unwrap();
    host.awakened_frame();
    host.awakened_frame();
    assert!(host.app.world().get::<Loaded>(replacement).is_some());
    assert_eq!(
        FileStore::read(&path).unwrap().files["/files/shared.rs"],
        [7]
    );
    let mut records = host.app.world_mut().query::<(&Collapsed, &ChildOf)>();
    assert!(records.iter(host.app.world()).any(|(collapsed, parent)| {
        parent.parent() == replacement && collapsed.0 == [7].into()
    }));
    drop((first, second));
}

#[test]
fn unavailable_native_pool_reports_load_failure_without_touching_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("folds.ron");
    let source = r#"(files:{"/files/shared.rs":[29]})"#;
    std::fs::write(&path, source).unwrap();
    let runtime = BlockingRuntime::new(
        BlockingPool::new("fold-short", 0, 0),
        BlockingPool::new("fold-long", 0, 0),
        BlockingPool::new("fold-process", 0, 0),
    );
    let mut host = HostFixture::new(&path);
    host.app.insert_resource(runtime);
    host.app.update();
    host.awakened_frame();
    let state = host.app.world().get::<State>(host.root).unwrap();
    assert_eq!(
        vmux_ecs::store::StateOps(state).phase(),
        crate::host::fold_preferences::Phase::Failed
    );
    assert!(vmux_ecs::store::StateOps(state).error().is_some());
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[cfg(unix)]
#[test]
fn file_store_read_rejects_fifo_and_symlink_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.ron");
    std::fs::write(&target, r#"(files:{})"#).unwrap();
    let link = dir.path().join("link.ron");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(FileStore::read(&link).is_err());

    let fifo = dir.path().join("pipe.ron");
    let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert!(FileStore::read(&fifo).is_err());
}
