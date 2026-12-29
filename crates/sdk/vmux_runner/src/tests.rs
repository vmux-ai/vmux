use std::num::NonZero;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bevy_app::{PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{AsyncChannelPlugin, MessageSender};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_ecs::{IoTask, IoTaskPlugin, OperationBundle, ShutdownPhase, ShutdownRequest};
use vmux_job::{BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, JobWake, Lane};

use super::*;

fn test_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn burst_wakes_coalesce_into_one_park_return() {
    let rt = test_runtime();
    let (handle, mut runner) = HeadlessTokioRunner::handles(rt.handle().clone());
    for _ in 0..8 {
        handle.wake();
    }
    assert_eq!(runner.park(Duration::from_secs(30)), ParkOutcome::Woken);
    assert!(!runner.try_recv_wake());
}

#[test]
fn idle_runner_wakes_on_housekeeping_floor() {
    let rt = test_runtime();
    let (_handle, mut runner) = HeadlessTokioRunner::handles(rt.handle().clone());
    assert_eq!(
        runner.park(Duration::from_millis(10)),
        ParkOutcome::TimedOut
    );
}

#[derive(Resource)]
struct LifecycleLog(Arc<Mutex<Vec<&'static str>>>);

#[derive(Resource)]
struct BarrierRelease {
    tx: Option<tokio::sync::oneshot::Sender<()>>,
    rx: Option<tokio::sync::oneshot::Receiver<()>>,
}

#[derive(Component)]
struct DrainEntity;

fn begin_barrier_drain(
    mut commands: Commands,
    mut release: ResMut<BarrierRelease>,
    state: Res<ShutdownState>,
    log: Res<LifecycleLog>,
) {
    assert_eq!(state.phase, ShutdownPhase::Draining);
    log.0.lock().unwrap().push("shutdown");
    commands.spawn((DrainEntity, ShutdownBarrier));
    if let Some(tx) = release.tx.take() {
        let _ = tx.send(());
    }
}

fn poll_barrier_release(
    mut commands: Commands,
    mut release: ResMut<BarrierRelease>,
    barriers: Query<Entity, With<DrainEntity>>,
    log: Res<LifecycleLog>,
) {
    let Some(rx) = release.rx.as_mut() else {
        return;
    };
    if rx.try_recv().is_ok() {
        release.rx = None;
        log.0.lock().unwrap().push("barrier_released");
        for entity in &barriers {
            commands.entity(entity).remove::<ShutdownBarrier>();
        }
    }
}

fn record_complete(state: Res<ShutdownState>, log: Res<LifecycleLog>) {
    assert_eq!(state.phase, ShutdownPhase::Complete);
    log.0.lock().unwrap().push("complete");
}

#[test]
fn shutdown_runs_schedule_drains_barrier_and_tokio_task_then_runs_complete() {
    let rt = test_runtime();
    let (handle, mut runner) = HeadlessTokioRunner::handles(rt.handle().clone());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));
    let log = Arc::new(Mutex::new(Vec::new()));
    let (start_tx, start_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let task_finished = Arc::new(AtomicBool::new(false));
    let task_flag = Arc::clone(&task_finished);
    let wake_handle = handle.clone();
    let task = TokioTask::spawn(rt.handle(), async move {
        start_rx.await.unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        let _ = done_tx.send(());
        wake_handle.wake();
        tokio::time::sleep(Duration::from_millis(15)).await;
        task_flag.store(true, Ordering::SeqCst);
    });

    let mut app = App::new();
    app.add_plugins(ShutdownPlugin)
        .insert_resource(LifecycleLog(Arc::clone(&log)))
        .insert_resource(BarrierRelease {
            tx: Some(start_tx),
            rx: Some(done_rx),
        })
        .add_systems(Shutdown, begin_barrier_drain)
        .add_systems(Update, poll_barrier_release)
        .add_systems(ShutdownComplete, record_complete);
    app.world_mut().spawn((task, ShutdownPending));

    handle.shutdown();
    let exit = runner.run(&mut app);
    assert_eq!(exit, AppExit::Success);
    assert!(task_finished.load(Ordering::SeqCst));
    assert_eq!(
        *log.lock().unwrap(),
        vec!["shutdown", "barrier_released", "complete"]
    );
    assert_eq!(
        app.world().resource::<ShutdownState>().phase,
        ShutdownPhase::Complete
    );
}

#[test]
fn shutdown_timeout_bounds_stuck_barrier() {
    let rt = test_runtime();
    let (handle, mut runner) = HeadlessTokioRunner::handles(rt.handle().clone());
    runner = runner.with_shutdown_timeout(Duration::from_millis(40));
    let mut app = App::new();
    app.add_plugins(ShutdownPlugin);
    app.world_mut().spawn(ShutdownBarrier);
    handle.shutdown();

    let started = Instant::now();
    let exit = runner.run(&mut app);
    assert_eq!(exit, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        app.world().resource::<ShutdownState>().phase,
        ShutdownPhase::Complete
    );
}

#[derive(Message, Clone)]
struct Ping(u32);

struct TickTag;

#[derive(Component)]
struct LoadedValue(u32);

#[derive(Component)]
struct ComputedValue(u32);

#[derive(Resource, Default)]
struct IntegrationState {
    ping: Option<u32>,
    deadline_fired: bool,
    io_value: Option<u32>,
    job_value: Option<u32>,
    updates: Arc<AtomicUsize>,
}

fn on_ping(
    mut reader: MessageReader<Ping>,
    mut state: ResMut<IntegrationState>,
    mut commands: Commands,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
) {
    for ping in reader.read() {
        state.ping = Some(ping.0);
        commands.spawn(IoTask::<LoadedValue>::spawn(async { Ok(LoadedValue(42)) }));
        let entity = commands.spawn(OperationBundle::named("runner-job")).id();
        assert!(
            BlockingTaskSpawned::from((
                &*runtime,
                wake.as_deref(),
                &mut commands,
                entity,
                Lane::Short,
                |_| ComputedValue(21 * 2)
            ))
            .0
        );
    }
}

fn on_deadline(_: On<DeadlineReached<TickTag>>, mut state: ResMut<IntegrationState>) {
    state.deadline_fired = true;
}

fn collect_io_and_jobs(
    io: Query<&LoadedValue>,
    jobs: Query<&ComputedValue>,
    mut state: ResMut<IntegrationState>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    state.updates.fetch_add(1, Ordering::SeqCst);
    for value in &io {
        state.io_value = Some(value.0);
    }
    for result in &jobs {
        state.job_value = Some(result.0);
    }
    if state.ping == Some(7)
        && state.deadline_fired
        && state.io_value == Some(42)
        && state.job_value == Some(42)
    {
        shutdown.write(ShutdownRequest::error(NonZero::new(3).unwrap()));
    }
}

#[test]
fn automatic_wake_wiring_drives_channels_deadlines_io_tasks_and_jobs() {
    let rt = test_runtime();
    let updates = Arc::new(AtomicUsize::new(0));
    let mut runner = HeadlessTokioRunner::new(rt.handle().clone())
        .with_housekeeping_floor(Duration::from_secs(30));

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        ShutdownPlugin,
        AsyncChannelPlugin::message::<Ping>(),
        DeadlinePlugin::<TickTag>::default(),
        IoTaskPlugin::<LoadedValue>::default(),
        vmux_job::JobsPlugin,
        BlockingTaskPlugin::<ComputedValue>::default(),
    ))
    .insert_resource(IntegrationState {
        updates: Arc::clone(&updates),
        ..Default::default()
    })
    .add_observer(on_deadline)
    .add_systems(Update, on_ping)
    .add_systems(PostUpdate, collect_io_and_jobs);

    let clock = app.world().resource::<Clock>().clone();
    app.world_mut().spawn(Deadline::<TickTag>::after(
        &clock,
        Duration::from_millis(20),
    ));
    let sender = app.world().resource::<MessageSender<Ping>>().clone();
    rt.spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        sender.send(Ping(7)).unwrap();
    });

    let started = Instant::now();
    let exit = runner.run(&mut app);
    assert_eq!(exit, AppExit::Error(NonZero::new(3).unwrap()));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "automatic wakes must complete well before the 30s housekeeping floor"
    );
    let state = app.world().resource::<IntegrationState>();
    assert_eq!(state.ping, Some(7));
    assert!(state.deadline_fired);
    assert_eq!(state.io_value, Some(42));
    assert_eq!(state.job_value, Some(42));
    assert!(updates.load(Ordering::SeqCst) >= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_async_coalesces_wakes_and_drains_shutdown_inside_tokio_runtime() {
    let (handle, mut runner) = HeadlessTokioRunner::handles(Handle::current());
    runner = runner.with_housekeeping_floor(Duration::from_secs(30));
    for _ in 0..6 {
        handle.wake();
    }
    assert_eq!(
        runner.park_async(Duration::from_secs(30)).await,
        ParkOutcome::Woken
    );
    assert!(!runner.try_recv_wake());

    let log = Arc::new(Mutex::new(Vec::new()));
    let (start_tx, start_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let task_finished = Arc::new(AtomicBool::new(false));
    let task_flag = Arc::clone(&task_finished);
    let wake_handle = handle.clone();
    let task = TokioTask::spawn(&Handle::current(), async move {
        start_rx.await.unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        let _ = done_tx.send(());
        wake_handle.wake();
        tokio::time::sleep(Duration::from_millis(15)).await;
        task_flag.store(true, Ordering::SeqCst);
    });

    let mut app = App::new();
    app.add_plugins(ShutdownPlugin)
        .insert_resource(LifecycleLog(Arc::clone(&log)))
        .insert_resource(BarrierRelease {
            tx: Some(start_tx),
            rx: Some(done_rx),
        })
        .add_systems(Shutdown, begin_barrier_drain)
        .add_systems(Update, poll_barrier_release)
        .add_systems(ShutdownComplete, record_complete);
    app.world_mut().spawn((task, ShutdownPending));

    let shutdown_handle = handle.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        shutdown_handle.shutdown_async().await;
    });

    let started = Instant::now();
    let exit = runner.run_async(&mut app).await;
    assert_eq!(exit, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(task_finished.load(Ordering::SeqCst));
    assert_eq!(
        *log.lock().unwrap(),
        vec!["shutdown", "barrier_released", "complete"]
    );
    assert_eq!(
        app.world().resource::<ShutdownState>().phase,
        ShutdownPhase::Complete
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn into_future_is_send_and_completes_on_handle_shutdown() {
    let (handle, runner) = HeadlessTokioRunner::handles(Handle::current());
    let runner = runner.with_housekeeping_floor(Duration::from_secs(30));
    let log = Arc::new(Mutex::new(Vec::new()));
    let (start_tx, start_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let wake_handle = handle.clone();
    tokio::spawn(async move {
        start_rx.await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let _ = done_tx.send(());
        wake_handle.wake();
    });

    let mut app = App::new();
    app.add_plugins(ShutdownPlugin)
        .insert_resource(LifecycleLog(Arc::clone(&log)))
        .insert_resource(BarrierRelease {
            tx: Some(start_tx),
            rx: Some(done_rx),
        })
        .add_systems(Shutdown, begin_barrier_drain)
        .add_systems(Update, poll_barrier_release)
        .add_systems(ShutdownComplete, record_complete);

    let started = Instant::now();
    let task = tokio::spawn(runner.run_detached(app));
    tokio::time::sleep(Duration::from_millis(15)).await;
    handle.shutdown();

    let exit = task.await.unwrap();
    assert_eq!(exit, AppExit::Success);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        *log.lock().unwrap(),
        vec!["shutdown", "barrier_released", "complete"]
    );
}

#[test]
fn headless_runner_plugin_runs_and_shuts_down_with_managed_runtime() {
    fn request_shutdown(mut writer: MessageWriter<ShutdownRequest>) {
        writer.write(ShutdownRequest::new(AppExit::Success));
    }

    let mut app = App::new();
    let exit = app
        .add_plugins(HeadlessRunnerPlugin::headless())
        .add_systems(Update, request_shutdown)
        .run();
    assert_eq!(exit, AppExit::Success);
}

#[test]
fn os_signal_platform_plugin_spawns_and_cleans_up_signal_listener() {
    #[derive(Resource, Default)]
    struct ListenerSeen(bool);

    fn observe_listener(
        listeners: Query<(), With<SignalListener>>,
        mut seen: ResMut<ListenerSeen>,
        mut writer: MessageWriter<ShutdownRequest>,
    ) {
        if !listeners.is_empty() {
            seen.0 = true;
            writer.write(ShutdownRequest::new(AppExit::Success));
        }
    }

    let rt = test_runtime();
    let mut runner = HeadlessTokioRunner::new(rt.handle().clone()).with_os_signals();
    let mut app = App::new();
    app.init_resource::<ListenerSeen>()
        .add_systems(Update, observe_listener);
    let exit = runner.run(&mut app);
    assert_eq!(exit, AppExit::Success);
    assert!(app.world().resource::<ListenerSeen>().0);
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<SignalListener>>()
            .iter(app.world())
            .count(),
        0
    );
}
