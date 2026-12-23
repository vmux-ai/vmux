use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_ecs::system::RunSystemOnce;

use super::*;

struct ChannelWake {
    output: mpsc::SyncSender<()>,
    source: JobWake,
}

impl std::task::Wake for ChannelWake {
    fn wake(self: Arc<Self>) {
        self.source.0.wake_by_ref();
        let _ = self.output.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.source.0.wake_by_ref();
        let _ = self.output.try_send(());
    }
}

#[test]
fn native_job_completion_wakes_result_consumers_and_canceled_owner_cleanup() {
    for canceled in [false, true] {
        let mut fixture = Fixture::new();
        let (native_wake, native_events) = mpsc::sync_channel(16);
        fixture
            .app
            .insert_resource(JobWake(Waker::from(Arc::new(ChannelWake {
                output: native_wake,
                source: JobWake(Waker::noop().clone()),
            }))));
        fixture.start();
        if canceled {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.operation)
                .insert(OperationState::Canceled);
            fixture.app.update();
        }
        while native_events.try_recv().is_ok() {}
        fixture.release.send(()).unwrap();
        native_events.recv_timeout(Duration::from_secs(3)).unwrap();
        let (collection_wake, collection_events) = mpsc::sync_channel(16);
        let source = fixture.app.world().resource::<JobWake>().clone();
        fixture
            .app
            .insert_resource(JobWake(Waker::from(Arc::new(ChannelWake {
                output: collection_wake,
                source,
            }))));
        fixture.app.update();
        assert!(
            collection_events.try_recv().is_ok(),
            "result delivery and native drain must wake the next ECS frame; canceled={canceled}"
        );
        if canceled {
            assert!(fixture.cleaned.load(Ordering::Acquire));
            assert!(!fixture.running());
        } else {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<JobResult<WriteProbe>>(fixture.operation)
                    .is_some()
            );
        }
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    owner: Entity,
    operation: Entity,
    release: mpsc::SyncSender<()>,
    started: mpsc::Receiver<()>,
    cleaned: Arc<AtomicBool>,
    cancellation_seen: Arc<AtomicBool>,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.insert_resource(BlockingRuntime::new(
            BlockingPool::new("job-drain", 1, 4),
            BlockingPool::new("unused", 0, 0),
            BlockingPool::new("unused", 0, 0),
        ))
        .add_plugins((JobsPlugin, JobPlugin::<WriteProbe>::default()));
        let owner = app.world_mut().spawn_empty().id();
        let (started_tx, started) = mpsc::sync_channel(1);
        let (release, release_rx) = mpsc::sync_channel(1);
        let cleaned = Arc::new(AtomicBool::new(false));
        let cancellation_seen = Arc::new(AtomicBool::new(false));
        let operation = app
            .world_mut()
            .spawn((
                Operation::bundle("test-write").unwrap(),
                ChildOf(owner),
                JobRequest(WriteProbe {
                    path: directory.path().join("written"),
                    started: started_tx,
                    release: Arc::new(Mutex::new(release_rx)),
                    cleaned: Arc::clone(&cleaned),
                    cancellation_seen: Arc::clone(&cancellation_seen),
                }),
            ))
            .id();
        Self {
            app,
            directory,
            owner,
            operation,
            release,
            started,
            cleaned,
            cancellation_seen,
        }
    }

    fn start(&mut self) {
        self.app.update();
        self.started.recv_timeout(Duration::from_secs(3)).unwrap();
    }

    fn running(&mut self) -> bool {
        let world = self.app.world_mut();
        world
            .query_filtered::<&OperationState, With<Operation>>()
            .iter(world)
            .any(|state| *state == OperationState::Running)
    }

    fn finish(&mut self) {
        self.release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            if self.cleaned.load(Ordering::Acquire) && !self.running() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            std::fs::read(self.directory.path().join("written")).unwrap(),
            b"native write"
        );
        assert!(
            self.app
                .world()
                .get::<JobResult<WriteProbe>>(self.operation)
                .is_none()
        );
    }
}

#[derive(Clone)]
struct WriteProbe {
    path: PathBuf,
    started: mpsc::SyncSender<()>,
    release: Arc<Mutex<mpsc::Receiver<()>>>,
    cleaned: Arc<AtomicBool>,
    cancellation_seen: Arc<AtomicBool>,
}

impl Job for WriteProbe {
    type Output = Output;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        self.started.send(()).unwrap();
        self.release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        self.cancellation_seen
            .store(cancel.is_canceled(), Ordering::Release);
        let mut file = File::create(self.path).unwrap();
        file.write_all(b"native write").unwrap();
        Output {
            file: Some(file),
            cleaned: self.cleaned,
        }
    }
}

struct Output {
    file: Option<File>,
    cleaned: Arc<AtomicBool>,
}

impl Drop for Output {
    fn drop(&mut self) {
        drop(self.file.take());
        self.cleaned.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
struct OrderedGateJob {
    id: u8,
    started: mpsc::Sender<u8>,
    release: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Job for OrderedGateJob {
    type Output = u8;

    fn run(self) -> Self::Output {
        self.started.send(self.id).unwrap();
        self.release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        self.id
    }
}

#[test]
fn serialize_per_target_policy_admits_one_job_at_a_time_in_fifo_order() {
    let mut app = App::new();
    app.add_plugins((JobsPlugin, JobPlugin::<OrderedGateJob>::default()));
    let target = app.world_mut().spawn_empty().id();
    let (started_tx, started_rx) = mpsc::channel();
    let (first_release_tx, first_release_rx) = mpsc::channel();
    let (second_release_tx, second_release_rx) = mpsc::channel();
    let first = app
        .world_mut()
        .spawn((
            Operation::bundle("test.serial").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            JobRequest(OrderedGateJob {
                id: 1,
                started: started_tx.clone(),
                release: Arc::new(Mutex::new(first_release_rx)),
            }),
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            Operation::bundle("test.serial").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            JobRequest(OrderedGateJob {
                id: 2,
                started: started_tx,
                release: Arc::new(Mutex::new(second_release_rx)),
            }),
        ))
        .id();

    app.update();
    app.update();
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
    assert!(started_rx.try_recv().is_err());
    assert_eq!(
        app.world().get::<OperationState>(second),
        Some(&OperationState::Pending)
    );

    first_release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .get::<JobResult<OrderedGateJob>>(first)
        .is_none()
    {
        assert!(Instant::now() < deadline);
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    app.world_mut()
        .trigger(vmux_ecs::OperationCompleted::from_result(first, &Ok(())));
    app.update();
    app.update();
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), 2);

    second_release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .get::<JobResult<OrderedGateJob>>(second)
        .is_none()
    {
        assert!(Instant::now() < deadline);
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        app.world()
            .get::<JobResult<OrderedGateJob>>(second)
            .unwrap()
            .0
            .as_ref()
            .ok(),
        Some(&2)
    );
}

#[test]
fn canceled_request_keeps_native_ownership_until_io_and_output_cleanup_finish() {
    let mut fixture = Fixture::new();
    fixture.start();
    *fixture
        .app
        .world_mut()
        .get_mut::<OperationState>(fixture.operation)
        .unwrap() = OperationState::Canceled;
    fixture.app.update();
    assert!(fixture.running());
    assert!(!fixture.cleaned.load(Ordering::Acquire));
    assert!(!fixture.directory.path().join("written").exists());
    fixture.finish();
}

#[test]
fn deleting_request_owner_does_not_drop_unfinished_native_io() {
    let mut fixture = Fixture::new();
    fixture.start();
    fixture.app.world_mut().entity_mut(fixture.owner).despawn();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(fixture.operation).is_err());
    assert!(fixture.running());
    assert!(!fixture.cleaned.load(Ordering::Acquire));
    fixture.finish();
}

#[test]
fn reparented_request_cannot_receive_old_native_result() {
    let mut fixture = Fixture::new();
    fixture.start();
    let other = fixture.app.world_mut().spawn_empty().id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.operation)
        .insert(ChildOf(other));
    fixture.app.update();
    assert!(fixture.running());
    assert_eq!(
        fixture.app.world().get::<OperationState>(fixture.operation),
        Some(&OperationState::Canceled)
    );
    fixture.finish();
}

#[test]
fn a_full_native_queue_keeps_request_pending_and_cancelable() {
    let mut fixture = Fixture::new();
    fixture.app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("queue-pressure", 1, 1),
        BlockingPool::new("unused", 0, 0),
        BlockingPool::new("unused", 0, 0),
    ));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let runtime = fixture.app.world().resource::<BlockingRuntime>();
    let first = runtime
        .spawn(None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let second = runtime.spawn(None, || ()).unwrap();
    let (drain_wake, drained) = mpsc::sync_channel(16);
    fixture
        .app
        .insert_resource(JobWake(Waker::from(Arc::new(ChannelWake {
            output: drain_wake,
            source: JobWake(Waker::noop().clone()),
        }))));
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(fixture.operation),
        Some(&OperationState::Pending)
    );
    *fixture
        .app
        .world_mut()
        .get_mut::<OperationState>(fixture.operation)
        .unwrap() = OperationState::Canceled;
    fixture.app.world_mut().run_schedule(PostUpdate);
    assert!(
        drained.try_recv().is_ok(),
        "canceling an unstarted native job must wake owner cleanup"
    );
    assert!(!fixture.running());
    let world = fixture.app.world_mut();
    assert!(
        world
            .query_filtered::<&OperationState, With<Operation>>()
            .iter(world)
            .all(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    );
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !first.is_finished() || !second.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(matches!(
        fixture.started.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(!fixture.directory.path().join("written").exists());
}

#[test]
fn late_frame_cancellation_signals_native_io_without_another_update() {
    for remove_owner in [false, true] {
        let mut fixture = Fixture::new();
        fixture.start();
        if remove_owner {
            fixture.app.world_mut().entity_mut(fixture.owner).despawn();
        } else {
            *fixture
                .app
                .world_mut()
                .get_mut::<OperationState>(fixture.operation)
                .unwrap() = OperationState::Canceled;
        }
        fixture.app.world_mut().run_schedule(PostUpdate);
        assert!(fixture.running());
        fixture.release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !fixture.cleaned.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(fixture.cancellation_seen.load(Ordering::Acquire));
        fixture.app.update();
        assert!(!fixture.running());
    }
}

#[test]
fn completed_native_result_remains_addressed_to_the_live_request() {
    let mut fixture = Fixture::new();
    fixture.start();
    fixture.release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world()
            .get::<JobResult<WriteProbe>>(fixture.operation)
            .is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        std::fs::read(fixture.directory.path().join("written")).unwrap(),
        b"native write"
    );
    assert!(!fixture.cleaned.load(Ordering::Acquire));
    *fixture
        .app
        .world_mut()
        .get_mut::<OperationState>(fixture.operation)
        .unwrap() = OperationState::Succeeded;
    fixture.app.update();
    assert!(fixture.cleaned.load(Ordering::Acquire));
    assert!(!fixture.running());
}

#[derive(Clone)]
struct AddOneJob(u32);

impl Job for AddOneJob {
    type Output = u32;

    fn run(self) -> Self::Output {
        self.0 + 1
    }
}

#[derive(Clone)]
struct DoubleJob(u32);

impl Job for DoubleJob {
    type Output = u32;

    fn run(self) -> Self::Output {
        self.0 * 2
    }
}

#[test]
fn tuple_job_plugin_registers_multiple_job_types() {
    let mut app = App::new();
    app.add_plugins((
        JobsPlugin,
        JobPlugin::<(AddOneJob, DoubleJob)>::default(),
        JobPlugin::<AddOneJob>::default(),
    ));
    let first = app
        .world_mut()
        .spawn((OperationBundle::named("add-one"), JobRequest(AddOneJob(4))))
        .id();
    let second = app
        .world_mut()
        .spawn((OperationBundle::named("double"), JobRequest(DoubleJob(7))))
        .id();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let first_done = app.world().get::<JobResult<AddOneJob>>(first);
        let second_done = app.world().get::<JobResult<DoubleJob>>(second);
        if let (Some(a), Some(b)) = (first_done, second_done) {
            assert_eq!(a.0.as_ref().ok().copied(), Some(5));
            assert_eq!(b.0.as_ref().ok().copied(), Some(14));
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn inserting_job_request_wakes_job_wake_and_tracks_active_captures() {
    let (wake_tx, wake_rx) = mpsc::sync_channel(8);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::sync_channel(1);

    let mut app = App::new();
    app.add_plugins((JobsPlugin, JobPlugin::<OrderedGateJob>::default()))
        .insert_resource(JobWake(Waker::from(Arc::new(ChannelWake {
            output: wake_tx,
            source: JobWake(Waker::noop().clone()),
        }))));

    let op = app
        .world_mut()
        .spawn((
            OperationBundle::named("wake.check"),
            JobRequest(OrderedGateJob {
                id: 1,
                started: started_tx,
                release: Arc::new(Mutex::new(release_rx)),
            }),
        ))
        .id();
    assert!(
        wake_rx.try_recv().is_ok(),
        "inserting JobRequest must wake JobWake"
    );

    app.update();
    app.update();
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
    let active = app
        .world_mut()
        .run_system_once(move |captures: ActiveJobCaptures| {
            (captures.contains(op), captures.count(), captures.is_empty())
        })
        .unwrap();
    assert_eq!(active, (true, 1, false));

    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<JobResult<OrderedGateJob>>(op).is_none() {
        assert!(Instant::now() < deadline);
        app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
    let after = app
        .world_mut()
        .run_system_once(move |captures: ActiveJobCaptures| {
            (captures.contains(op), captures.count(), captures.is_empty())
        })
        .unwrap();
    assert_eq!(after, (false, 0, true));
}
