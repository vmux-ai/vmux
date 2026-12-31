use std::future::{self, Future};
use std::pin::Pin;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_tasks::TaskPoolBuilder;
use vmux_ecs::{AsyncTask, TaskOutcome, TaskPlugin, TaskWake, TaskWaker};

struct ChannelWake(mpsc::SyncSender<()>);

impl Wake for ChannelWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

#[test]
fn task_plugin_auto_binds_task_waker_from_task_wake_resource() {
    let pool = TaskPoolBuilder::new().num_threads(1).build();
    let (wake_tx, wake_rx) = mpsc::sync_channel(8);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut app = App::new();
    app.add_plugins(TaskPlugin::<u32>::default())
        .insert_resource(TaskWake(Waker::from(Arc::new(ChannelWake(wake_tx)))));

    let entity = app
        .world_mut()
        .spawn(AsyncTask::from(pool.spawn(async move {
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            42u32
        })))
        .id();

    assert!(app.world().get::<TaskWaker>(entity).unwrap().0.is_some());
    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    app.update();
    while wake_rx.try_recv().is_ok() {}
    assert!(app.world().get::<TaskOutcome<u32>>(entity).is_none());

    release_tx.send(()).unwrap();
    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    app.update();
    assert_eq!(
        app.world_mut()
            .get_mut::<TaskOutcome<u32>>(entity)
            .unwrap()
            .value
            .take(),
        Some(Ok(42))
    );
}

#[test]
fn task_plugin_binds_unbound_waker_when_task_wake_arrives_later() {
    let pool = TaskPoolBuilder::new().num_threads(1).build();
    let (wake_tx, wake_rx) = mpsc::sync_channel(8);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let mut app = App::new();
    app.add_plugins(TaskPlugin::<u32>::default());

    let entity = app
        .world_mut()
        .spawn(AsyncTask::from(pool.spawn(async move {
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            99u32
        })))
        .id();
    assert!(app.world().get::<TaskWaker>(entity).unwrap().0.is_none());

    app.insert_resource(TaskWake(Waker::from(Arc::new(ChannelWake(wake_tx)))));
    app.update();
    assert!(app.world().get::<TaskWaker>(entity).unwrap().0.is_some());
    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    release_tx.send(()).unwrap();
    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while app.world().get::<TaskOutcome<u32>>(entity).is_none() {
        assert!(Instant::now() < deadline);
        app.update();
        thread::yield_now();
    }
    assert_eq!(
        app.world_mut()
            .get_mut::<TaskOutcome<u32>>(entity)
            .unwrap()
            .value
            .take(),
        Some(Ok(99))
    );
}

#[test]
fn task_wake_poll_once_polls_ready_and_pending_futures() {
    let (wake_tx, _wake_rx) = mpsc::sync_channel(4);
    let wake = TaskWake(Waker::from(Arc::new(ChannelWake(wake_tx))));
    let mut context = Context::from_waker(&wake.0);
    let mut ready = future::ready(7u32);
    assert_eq!(Pin::new(&mut ready).poll(&mut context), Poll::Ready(7));
    let mut pending = future::pending::<u32>();
    assert_eq!(Pin::new(&mut pending).poll(&mut context), Poll::Pending);
}
