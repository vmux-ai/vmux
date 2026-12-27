use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::World;
use vmux_job::{
    AsyncTaskCompleted, AsyncTaskError, AsyncTaskFailed, AsyncTaskPlugin, BlockingPool,
    BlockingRuntime, CancelToken, JobWake, Lane, PendingAsyncTask, RunningAsyncTask,
};

struct Notify(mpsc::SyncSender<()>);

impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

fn drive_until(app: &mut App, predicate: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        if predicate(app.world()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for async task"
        );
        thread::yield_now();
    }
}

#[derive(Clone, Debug)]
enum DemoRequest {
    Double(u32),
    Fail(&'static str),
    Panic(&'static str),
}

fn run_demo(request: DemoRequest, _cancel: CancelToken) -> Result<u32, String> {
    match request {
        DemoRequest::Double(value) => Ok(value * 2),
        DemoRequest::Fail(message) => Err(message.to_string()),
        DemoRequest::Panic(message) => panic!("{message}"),
    }
}

#[test]
fn completes_fails_and_catches_panics_into_typed_components() {
    let mut app = App::new();
    app.add_plugins((
        AsyncTaskPlugin::<DemoRequest, u32, String>::new(run_demo),
        AsyncTaskPlugin::<DemoRequest, u32, String>::new(run_demo),
    ));

    let ok_entity = app
        .world_mut()
        .spawn(PendingAsyncTask::from(DemoRequest::Double(21)))
        .id();
    let err_entity = app
        .world_mut()
        .spawn(PendingAsyncTask {
            request: DemoRequest::Fail("bad input"),
            lane: Lane::Long,
        })
        .id();
    let panic_entity = app
        .world_mut()
        .spawn(PendingAsyncTask::from(DemoRequest::Panic("boom")))
        .id();

    drive_until(&mut app, |world| {
        world.get::<AsyncTaskCompleted<u32>>(ok_entity).is_some()
            && world.get::<AsyncTaskFailed<String>>(err_entity).is_some()
            && world.get::<AsyncTaskFailed<String>>(panic_entity).is_some()
    });

    assert_eq!(
        app.world().get::<AsyncTaskCompleted<u32>>(ok_entity),
        Some(&AsyncTaskCompleted(42))
    );
    assert!(
        app.world()
            .get::<RunningAsyncTask<u32, String>>(ok_entity)
            .is_none()
    );
    assert_eq!(
        app.world().get::<AsyncTaskFailed<String>>(err_entity),
        Some(&AsyncTaskFailed {
            error: AsyncTaskError::Failed("bad input".into()),
        })
    );
    assert_eq!(
        app.world().get::<AsyncTaskFailed<String>>(panic_entity),
        Some(&AsyncTaskFailed {
            error: AsyncTaskError::Panicked {
                message: "boom".into(),
            },
        })
    );
}

#[test]
fn despawning_running_entity_triggers_cancel_token_and_wakes() {
    #[derive(Clone)]
    struct WaitRequest {
        started: mpsc::SyncSender<()>,
        saw_cancel: Arc<AtomicBool>,
        finished: mpsc::SyncSender<()>,
    }

    fn wait_for_cancel(request: WaitRequest, cancel: CancelToken) -> Result<(), String> {
        let _ = request.started.send(());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !cancel.is_canceled() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        request
            .saw_cancel
            .store(cancel.is_canceled(), Ordering::Release);
        let _ = request.finished.send(());
        Ok(())
    }

    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (finished_tx, finished_rx) = mpsc::sync_channel(1);
    let (wake_tx, wake_rx) = mpsc::sync_channel(8);
    let saw_cancel = Arc::new(AtomicBool::new(false));

    let mut app = App::new();
    app.insert_resource(JobWake(Waker::from(Arc::new(Notify(wake_tx)))))
        .add_plugins(AsyncTaskPlugin::<WaitRequest, (), String>::new(
            wait_for_cancel,
        ));

    let entity = app
        .world_mut()
        .spawn(PendingAsyncTask::from(WaitRequest {
            started: started_tx,
            saw_cancel: Arc::clone(&saw_cancel),
            finished: finished_tx,
        }))
        .id();

    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    app.update();
    assert!(
        app.world()
            .get::<RunningAsyncTask<(), String>>(entity)
            .is_some()
    );
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    app.world_mut().entity_mut(entity).despawn();
    finished_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(saw_cancel.load(Ordering::Acquire));
}

#[test]
fn unavailable_pool_surfaces_structured_unavailable_error() {
    let mut app = App::new();
    app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("empty-short", 0, 0),
        BlockingPool::new("empty-long", 0, 0),
        BlockingPool::new("empty-proc", 0, 0),
    ))
    .add_plugins(AsyncTaskPlugin::<DemoRequest, u32, String>::new(run_demo));

    let entity = app
        .world_mut()
        .spawn(PendingAsyncTask::from(DemoRequest::Double(3)))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<AsyncTaskFailed<String>>(entity),
        Some(&AsyncTaskFailed {
            error: AsyncTaskError::Unavailable,
        })
    );
    assert!(
        app.world()
            .get::<PendingAsyncTask<DemoRequest>>(entity)
            .is_none()
    );
}
