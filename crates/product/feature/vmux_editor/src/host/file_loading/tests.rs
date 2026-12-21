use std::sync::{Arc, mpsc};
use std::task::Wake;
use std::time::Duration;

use vmux_ecs::profile::ActiveProfile;
use vmux_job::blocking::{BlockingPool, BlockingRuntime, BlockingRuntimeOps, BlockingTask, Lane};

use super::super::fold_filesystem::{FileStore, FileWake};
use super::super::fold_preferences::{Root, Snapshot};

use super::*;

struct HostWake(mpsc::Sender<()>);

impl Wake for HostWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

struct BlockedWorker {
    task: BlockingTask<()>,
    release: Option<mpsc::SyncSender<()>>,
}

impl BlockedWorker {
    fn new(runtime: &BlockingRuntime) -> Self {
        let (started, running) = mpsc::sync_channel(1);
        let (release, blocked) = mpsc::sync_channel(1);
        let task = BlockingRuntimeOps(runtime)
            .try_spawn(Lane::Short, None, move || {
                started.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
            })
            .unwrap();
        running.recv_timeout(Duration::from_secs(5)).unwrap();
        Self {
            task,
            release: Some(release),
        }
    }

    fn release(mut self) {
        self.release.take().unwrap().send(()).unwrap();
    }
}

impl Drop for BlockedWorker {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        self.task.cancel();
    }
}

struct Host {
    app: App,
    view: Entity,
    directory: tempfile::TempDir,
    wake: mpsc::Receiver<()>,
}

impl Host {
    fn new(name: &str, content: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(name);
        std::fs::write(&path, content).unwrap();
        let (sender, wake) = mpsc::channel();
        let mut app = App::new();
        app.add_plugins(super::super::file_lifecycle::FileLifecyclePlugin)
            .insert_non_send(bevy_cef::prelude::Browsers::default())
            .insert_resource(JobWake(Arc::new(HostWake(sender)).into()))
            .insert_resource(BlockingRuntime::new(
                BlockingPool::new("file-loading", 1, 1),
                BlockingPool::new("file-loading-long", 0, 0),
                BlockingPool::new("file-loading-process", 0, 0),
            ));
        let view = app.world_mut().spawn(FileView { path }).id();
        Self {
            app,
            view,
            directory,
            wake,
        }
    }

    fn frame(&mut self) {
        self.wake.recv_timeout(Duration::from_secs(5)).unwrap();
        self.app.update();
    }

    fn ready(&mut self) {
        while self.app.world().get::<FileLoadTask>(self.view).is_some() {
            self.frame();
        }
    }

    fn inspected(&mut self) {
        let worker = BlockedWorker::new(self.app.world().resource::<BlockingRuntime>());
        self.app.update();
        worker.release();
        self.frame();
    }
}

#[test]
fn loaded_editor_projects_fold_preferences_from_the_same_native_runtime() {
    let mut host = Host::new("file.rs", "fn main() {\n    work();\n}\n");
    let path = std::path::PathBuf::from(vmux_path::PathIdentity::resolve(
        host.directory.path().join("file.rs"),
    ));
    let store = host.directory.path().join("folds.ron");
    FileStore::write(
        &store,
        &Snapshot {
            files: [(path.to_string_lossy().into_owned(), vec![0])].into(),
        },
    )
    .unwrap();
    let wake = host.app.world().resource::<JobWake>().0.clone();
    host.app
        .add_plugins(super::super::fold_store::FoldStorePlugin)
        .insert_resource(FileWake(wake));
    host.app.world_mut().spawn((
        Root(store),
        ActiveProfile(vmux_ecs::profile::Profile::current()),
    ));
    host.app.update();
    host.ready();
    loop {
        let editor = crate::host::editor::Edit::read(host.app.world(), host.view).unwrap();
        if editor.folds.collapsed.contains(&0) {
            break;
        }
        host.frame();
    }
    assert_eq!(
        crate::host::edit::buffer::TextBufferOps(
            crate::host::editor::Edit::read(host.app.world(), host.view)
                .unwrap()
                .core
                .buffer
        )
        .text(),
        "fn main() {\n    work();\n}\n"
    );
}

#[test]
fn real_file_publication_finishes_using_only_native_woken_frames() {
    let mut host = Host::new("file.rs", "fn main() {}\n");
    host.app.update();
    host.ready();
    assert_eq!(
        crate::host::edit::buffer::TextBufferOps(
            crate::host::editor::Edit::read(host.app.world(), host.view)
                .unwrap()
                .core
                .buffer
        )
        .text(),
        "fn main() {}\n"
    );
}

#[test]
fn path_replacement_refuses_a_submitted_read_for_the_previous_file() {
    let mut host = Host::new("previous.rs", "previous\n");
    let latest = host.directory.path().join("latest.rs");
    std::fs::write(&latest, "latest\n").unwrap();
    host.inspected();
    let worker = BlockedWorker::new(host.app.world().resource::<BlockingRuntime>());
    host.app.update();
    host.app
        .world_mut()
        .get_mut::<FileView>(host.view)
        .unwrap()
        .path = latest;
    host.app.update();
    worker.release();
    host.ready();
    assert_eq!(
        crate::host::edit::buffer::TextBufferOps(
            crate::host::editor::Edit::read(host.app.world(), host.view)
                .unwrap()
                .core
                .buffer
        )
        .text(),
        "latest\n"
    );
}

#[test]
fn canceling_the_accepted_operation_stops_its_page_load_without_retry() {
    let mut host = Host::new("file.rs", "canceled\n");
    host.inspected();
    let worker = BlockedWorker::new(host.app.world().resource::<BlockingRuntime>());
    host.app.update();
    let operation = host
        .app
        .world()
        .get::<FileLoadTask>(host.view)
        .unwrap()
        .operation;
    host.app
        .world_mut()
        .entity_mut(operation)
        .insert(OperationState::Canceled);
    host.app.update();
    worker.release();
    host.ready();
    host.frame();
    assert!(crate::host::editor::Edit::read(host.app.world(), host.view).is_none());
    assert!(
        LoadFailure::parse(
            &host
                .app
                .world()
                .get::<FileBuffer>(host.view)
                .unwrap()
                .language
        )
        .is_some()
    );
}

#[test]
fn view_removal_keeps_native_drain_owned_until_the_submitted_read_retires() {
    let mut host = Host::new("file.rs", "retired\n");
    host.inspected();
    let worker = BlockedWorker::new(host.app.world().resource::<BlockingRuntime>());
    host.app.update();
    host.app.world_mut().despawn(host.view);
    host.app.update();
    let retained = host
        .app
        .world_mut()
        .query_filtered::<Entity, With<Operation>>()
        .iter(host.app.world())
        .count();
    assert!(retained > 0);
    worker.release();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let timeout = deadline
            .checked_duration_since(std::time::Instant::now())
            .expect("native file read did not retire before its deadline");
        host.wake.recv_timeout(timeout).unwrap();
        host.app.update();
        let remaining = host
            .app
            .world_mut()
            .query_filtered::<Entity, With<Operation>>()
            .iter(host.app.world())
            .count();
        if remaining == 0 {
            break;
        }
    }
    assert!(host.app.world().get_entity(host.view).is_err());
}

#[test]
fn directory_loading_applies_native_entries_in_directories_first_name_order() {
    let mut host = Host::new("b.txt", "");
    std::fs::write(host.directory.path().join("a.txt"), "").unwrap();
    std::fs::create_dir(host.directory.path().join("zdir")).unwrap();
    host.app
        .world_mut()
        .get_mut::<FileView>(host.view)
        .unwrap()
        .path = host.directory.path().to_path_buf();
    host.app.update();
    host.ready();
    let names: Vec<_> = host
        .app
        .world()
        .get::<FileDir>(host.view)
        .unwrap()
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["zdir", "a.txt", "b.txt"]);
}

#[test]
fn file_growth_is_refused_by_the_accepted_native_read_limit() {
    let mut host = Host::new("growing.txt", "123");
    let path = host.directory.path().join("growing.txt");
    let job = host
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.file.read").unwrap(),
            JobRequest(Bytes {
                path: path.clone(),
                maximum: 4,
            }),
        ))
        .id();
    std::fs::write(&path, "123456789").unwrap();
    host.app.update();
    while host.app.world().get::<JobResult<Bytes>>(job).is_none() {
        host.frame();
    }
    assert!(
        host.app
            .world()
            .get::<JobResult<Bytes>>(job)
            .unwrap()
            .0
            .as_ref()
            .unwrap()
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "123456789");
}
