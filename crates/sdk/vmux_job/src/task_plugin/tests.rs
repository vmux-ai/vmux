use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::{
    Operation, OperationAdmitted, OperationBundle, OperationCompleted, OperationPolicy,
    OperationState, OperationTarget,
};

use super::*;
use crate::blocking::BlockingPool;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct Computed(u32);

#[derive(Component)]
struct PendingCompute(u32);

#[derive(Component)]
struct PendingSerial {
    id: u8,
    started: mpsc::Sender<u8>,
    release: Arc<Mutex<mpsc::Receiver<()>>>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct SerialOutput(u8);

type GateInput = (
    Entity,
    mpsc::SyncSender<()>,
    mpsc::Receiver<()>,
    Arc<AtomicBool>,
);

struct NotifyWake(mpsc::SyncSender<()>);

impl Wake for NotifyWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        JobsPlugin,
        BlockingTaskPlugin::<Computed>::default(),
        BlockingTaskPlugin::<Computed>::default(),
    ));
    app
}

fn wait_until(app: &mut App, check: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        if check(app.world()) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for task");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn completing_a_blocking_task_inserts_output_and_cleans_up_terminal_operation() {
    let mut app = test_app();
    let entity = app
        .world_mut()
        .spawn(OperationBundle::named("compute"))
        .id();
    let spawned = app
        .world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                BlockingTaskSpawned::from((
                    &*runtime,
                    wake.as_deref(),
                    &mut commands,
                    entity,
                    Lane::Short,
                    |_| Computed(42),
                ))
                .0
            },
        )
        .unwrap();
    assert!(spawned);

    wait_until(&mut app, |world| world.get::<Computed>(entity).is_some());
    assert_eq!(app.world().get::<Computed>(entity), Some(&Computed(42)));
    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(entity)
            .is_none()
    );
    assert!(
        app.world()
            .get::<BlockingTaskFailed<Computed>>(entity)
            .is_none()
    );

    *app.world_mut().get_mut::<OperationState>(entity).unwrap() = OperationState::Succeeded;
    app.update();
    assert!(app.world().get::<Computed>(entity).is_none());
}

#[test]
fn cancellation_group_cancels_matching_tasks_and_preserves_other_groups() {
    let mut app = test_app();
    let (started_a_tx, started_a_rx) = mpsc::sync_channel(1);
    let (release_a_tx, release_a_rx) = mpsc::sync_channel(1);
    let (started_b_tx, started_b_rx) = mpsc::sync_channel(1);
    let (release_b_tx, release_b_rx) = mpsc::sync_channel(1);
    let canceled_a = Arc::new(AtomicBool::new(false));
    let canceled_a_worker = Arc::clone(&canceled_a);
    let canceled_b = Arc::new(AtomicBool::new(false));
    let canceled_b_worker = Arc::clone(&canceled_b);

    let entity_a = app
        .world_mut()
        .spawn(OperationBundle::named("group-a"))
        .id();
    let entity_b = app
        .world_mut()
        .spawn((OperationBundle::named("group-b"), CancellationGroup(2)))
        .id();

    let input: (GateInput, GateInput) = (
        (entity_a, started_a_tx, release_a_rx, canceled_a_worker),
        (entity_b, started_b_tx, release_b_rx, canceled_b_worker),
    );
    app.world_mut()
        .run_system_once_with(
            |In((
                (entity_a, started_a_tx, release_a_rx, canceled_a_worker),
                (entity_b, started_b_tx, release_b_rx, canceled_b_worker),
            )): In<(GateInput, GateInput)>,
             runtime: Res<BlockingRuntime>,
             wake: Option<Res<JobWake>>,
             mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity_a,
                        Lane::Short,
                        Some(CancellationGroup(1)),
                        move |cancel: CancelToken| {
                            started_a_tx.send(()).unwrap();
                            release_a_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            canceled_a_worker.store(cancel.is_canceled(), Ordering::Release);
                            Computed(1)
                        },
                    ))
                    .0
                );
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity_b,
                        Lane::Short,
                        move |cancel: CancelToken| {
                            started_b_tx.send(()).unwrap();
                            release_b_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            canceled_b_worker.store(cancel.is_canceled(), Ordering::Release);
                            Computed(2)
                        },
                    ))
                    .0
                );
            },
            input,
        )
        .unwrap();

    started_a_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    started_b_rx.recv_timeout(Duration::from_secs(3)).unwrap();

    app.world_mut()
        .write_message(CancelBlockingGroup(CancellationGroup(1)));
    app.update();

    assert_eq!(
        app.world().get::<OperationState>(entity_a),
        Some(&OperationState::Canceled)
    );
    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(entity_a)
            .is_none()
    );
    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(entity_b)
            .is_some()
    );

    release_a_tx.send(()).unwrap();
    release_b_tx.send(()).unwrap();
    wait_until(&mut app, |world| {
        world.get::<Computed>(entity_b).is_some() && canceled_a.load(Ordering::Acquire)
    });

    assert!(canceled_a.load(Ordering::Acquire));
    assert!(!canceled_b.load(Ordering::Acquire));
    assert!(app.world().get::<Computed>(entity_a).is_none());
    assert_eq!(app.world().get::<Computed>(entity_b), Some(&Computed(2)));
}

#[test]
fn cancellation_group_component_cancels_task_spawned_without_explicit_group() {
    let mut app = test_app();
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let canceled_seen = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&canceled_seen);

    let entity = app.world_mut().spawn(CancellationGroup(99)).id();
    app.world_mut()
        .run_system_once_with(
            |In((entity, started_tx, release_rx, worker_flag)): In<GateInput>,
             runtime: Res<BlockingRuntime>,
             wake: Option<Res<JobWake>>,
             mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        move |cancel: CancelToken| {
                            started_tx.send(()).unwrap();
                            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            worker_flag.store(cancel.is_canceled(), Ordering::Release);
                            Computed(99)
                        },
                    ))
                    .0
                );
            },
            (entity, started_tx, release_rx, worker_flag),
        )
        .unwrap();

    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    app.world_mut()
        .write_message(CancelBlockingGroup(CancellationGroup(99)));
    app.update();

    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(entity)
            .is_none()
    );
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !canceled_seen.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    app.update();
    assert!(app.world().get::<Computed>(entity).is_none());
}

#[test]
fn despawning_entity_signals_cancel_token_immediately() {
    let mut app = test_app();
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let canceled_seen = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&canceled_seen);

    let entity = app.world_mut().spawn_empty().id();
    app.world_mut()
        .run_system_once_with(
            |In((entity, started_tx, release_rx, worker_flag)): In<GateInput>,
             runtime: Res<BlockingRuntime>,
             wake: Option<Res<JobWake>>,
             mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        move |cancel: CancelToken| {
                            started_tx.send(()).unwrap();
                            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            worker_flag.store(cancel.is_canceled(), Ordering::Release);
                            Computed(7)
                        },
                    ))
                    .0
                );
            },
            (entity, started_tx, release_rx, worker_flag),
        )
        .unwrap();

    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    app.world_mut().entity_mut(entity).despawn();
    release_tx.send(()).unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    while !canceled_seen.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn worker_panic_inserts_blocking_task_failed_and_retry_clears_it() {
    let mut app = test_app();
    let entity = app.world_mut().spawn_empty().id();
    app.world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        |_| -> Computed {
                            panic!("worker exploded");
                        },
                    ))
                    .0
                );
            },
        )
        .unwrap();

    wait_until(&mut app, |world| {
        world.get::<BlockingTaskFailed<Computed>>(entity).is_some()
    });
    let failed = app
        .world()
        .get::<BlockingTaskFailed<Computed>>(entity)
        .unwrap();
    assert_eq!(
        failed.error,
        BlockingTaskError::Panicked {
            message: "worker exploded".to_string(),
        }
    );
    assert_eq!(
        failed.to_string(),
        "blocking task panicked: worker exploded"
    );

    app.world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        |_| Computed(10),
                    ))
                    .0
                );
            },
        )
        .unwrap();
    assert!(
        app.world()
            .get::<BlockingTaskFailed<Computed>>(entity)
            .is_none()
    );
    wait_until(&mut app, |world| world.get::<Computed>(entity).is_some());
    assert_eq!(app.world().get::<Computed>(entity), Some(&Computed(10)));
}

#[test]
fn lane_backpressure_defers_submission_until_capacity_wakes_and_retry_succeeds() {
    fn submit_pending(
        pending: Query<(Entity, &PendingCompute), Without<BlockingTaskRunning<Computed>>>,
        runtime: Res<BlockingRuntime>,
        wake: Option<Res<JobWake>>,
        mut commands: Commands,
    ) {
        for (entity, request) in &pending {
            let value = request.0;
            if BlockingTaskSpawned::from((
                &*runtime,
                wake.as_deref(),
                &mut commands,
                entity,
                Lane::Short,
                move |_| Computed(value * 2),
            ))
            .0
            {
                commands.entity(entity).remove::<PendingCompute>();
            }
        }
    }

    let mut app = App::new();
    let (wake_tx, wake_rx) = mpsc::sync_channel(16);
    app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("backpressure", 1, 1),
        BlockingPool::new("unused", 0, 0),
        BlockingPool::new("unused", 0, 0),
    ))
    .insert_resource(JobWake(Waker::from(Arc::new(NotifyWake(wake_tx)))))
    .add_plugins((JobsPlugin, BlockingTaskPlugin::<Computed>::default()))
    .add_systems(Update, submit_pending.in_set(JobSet::Submit));

    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let runtime = app.world().resource::<BlockingRuntime>();
    let first = runtime
        .spawn(None, move || {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let second = runtime.spawn(None, || ()).unwrap();

    let entity = app.world_mut().spawn(PendingCompute(21)).id();
    app.update();
    assert!(app.world().get::<PendingCompute>(entity).is_some());
    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(entity)
            .is_none()
    );
    while wake_rx.try_recv().is_ok() {}

    release_tx.send(()).unwrap();
    wake_rx.recv_timeout(Duration::from_secs(3)).unwrap();

    wait_until(&mut app, |world| world.get::<Computed>(entity).is_some());
    assert_eq!(app.world().get::<Computed>(entity), Some(&Computed(42)));
    assert!(app.world().get::<PendingCompute>(entity).is_none());

    let deadline = Instant::now() + Duration::from_secs(3);
    while !first.is_finished() || !second.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

#[test]
fn unavailable_lane_reports_error_on_try_spawn_and_marks_failed_on_spawn() {
    let mut app = App::new();
    let (wake_tx, wake_rx) = mpsc::sync_channel(16);
    app.insert_resource(BlockingRuntime::new(
        BlockingPool::new("short-ok", 1, 2),
        BlockingPool::new("long-off", 0, 0),
        BlockingPool::new("process-off", 0, 0),
    ))
    .insert_resource(JobWake(Waker::from(Arc::new(NotifyWake(wake_tx)))))
    .add_plugins((JobsPlugin, BlockingTaskPlugin::<Computed>::default()));

    let first = app.world_mut().spawn_empty().id();
    let second = app.world_mut().spawn_empty().id();
    let try_result = app
        .world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                let err = BlockingTaskAttempt::try_from((
                    &*runtime,
                    wake.as_deref(),
                    &mut commands,
                    first,
                    Lane::Long,
                    |_| Computed(1),
                ));
                let handled = BlockingTaskSpawned::from((
                    &*runtime,
                    wake.as_deref(),
                    &mut commands,
                    second,
                    Lane::Process,
                    |_| Computed(2),
                ))
                .0;
                (err, handled)
            },
        )
        .unwrap();

    assert_eq!(try_result, (Err(SpawnError::Unavailable), true));
    assert!(wake_rx.try_recv().is_ok());
    assert!(
        app.world()
            .get::<BlockingTaskFailed<Computed>>(first)
            .is_none()
    );
    assert_eq!(
        app.world()
            .get::<BlockingTaskFailed<Computed>>(second)
            .map(|failed| &failed.error),
        Some(&BlockingTaskError::Unavailable)
    );

    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let canceled_seen = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&canceled_seen);
    let replacing = app.world_mut().spawn_empty().id();
    app.world_mut()
        .run_system_once_with(
            |In((entity, started_tx, release_rx, worker_flag)): In<GateInput>,
             runtime: Res<BlockingRuntime>,
             wake: Option<Res<JobWake>>,
             mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        move |cancel: CancelToken| {
                            started_tx.send(()).unwrap();
                            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            worker_flag.store(cancel.is_canceled(), Ordering::Release);
                            Computed(99)
                        },
                    ))
                    .0
                );
            },
            (replacing, started_tx, release_rx, worker_flag),
        )
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    app.world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        replacing,
                        Lane::Process,
                        |_| Computed(100),
                    ))
                    .0
                );
            },
        )
        .unwrap();
    assert!(
        app.world()
            .get::<BlockingTaskRunning<Computed>>(replacing)
            .is_none()
    );
    release_tx.send(()).unwrap();
    wait_until(&mut app, |_| canceled_seen.load(Ordering::Acquire));
    app.update();
    assert!(app.world().get::<Computed>(replacing).is_none());
    assert_eq!(
        app.world()
            .get::<BlockingTaskFailed<Computed>>(replacing)
            .map(|failed| &failed.error),
        Some(&BlockingTaskError::Unavailable)
    );
}

#[test]
fn job_wake_fires_on_submit_worker_completion_and_collection() {
    let mut app = test_app();
    let (wake_tx, wake_rx) = mpsc::sync_channel(16);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    app.insert_resource(JobWake(Waker::from(Arc::new(NotifyWake(wake_tx)))));

    let entity = app.world_mut().spawn_empty().id();
    app.world_mut()
        .run_system_once_with(
            move |In((started_tx, release_rx)): In<(mpsc::SyncSender<()>, mpsc::Receiver<()>)>,
                  runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        entity,
                        Lane::Short,
                        move |_| {
                            started_tx.send(()).unwrap();
                            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                            Computed(5)
                        },
                    ))
                    .0
                );
            },
            (started_tx, release_rx),
        )
        .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    while wake_rx.try_recv().is_ok() {}

    release_tx.send(()).unwrap();
    wake_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    while wake_rx.try_recv().is_ok() {}

    app.update();
    assert_eq!(app.world().get::<Computed>(entity), Some(&Computed(5)));
    assert!(wake_rx.try_recv().is_ok());
}

#[test]
fn serialize_per_target_admits_blocking_tasks_in_fifo_order() {
    type PendingSerialQuery<'w, 's> = Query<
        'w,
        's,
        (
            Entity,
            &'static PendingSerial,
            Option<&'static OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (With<Operation>, Without<BlockingTaskRunning<SerialOutput>>),
    >;

    fn submit_serial(
        pending: PendingSerialQuery,
        runtime: Res<BlockingRuntime>,
        wake: Option<Res<JobWake>>,
        mut commands: Commands,
    ) {
        for (entity, request, policy, admitted) in &pending {
            if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
                continue;
            }
            let id = request.id;
            let started = request.started.clone();
            let release = Arc::clone(&request.release);
            if BlockingTaskSpawned::from((
                &*runtime,
                wake.as_deref(),
                &mut commands,
                entity,
                Lane::Short,
                move |_| {
                    started.send(id).unwrap();
                    release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                    SerialOutput(id)
                },
            ))
            .0
            {
                commands
                    .entity(entity)
                    .remove::<PendingSerial>()
                    .insert(OperationState::Running);
            }
        }
    }

    let mut app = App::new();
    app.add_plugins((JobsPlugin, BlockingTaskPlugin::<SerialOutput>::default()))
        .add_systems(Update, submit_serial.in_set(JobSet::Submit));

    let target = app.world_mut().spawn_empty().id();
    let (started_tx, started_rx) = mpsc::channel();
    let (first_release_tx, first_release_rx) = mpsc::channel();
    let (second_release_tx, second_release_rx) = mpsc::channel();

    let first = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.serial").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            PendingSerial {
                id: 1,
                started: started_tx.clone(),
                release: Arc::new(Mutex::new(first_release_rx)),
            },
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.serial").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            PendingSerial {
                id: 2,
                started: started_tx,
                release: Arc::new(Mutex::new(second_release_rx)),
            },
        ))
        .id();

    app.update();
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
    assert!(started_rx.try_recv().is_err());
    assert_eq!(
        app.world().get::<OperationState>(second),
        Some(&OperationState::Pending)
    );

    first_release_tx.send(()).unwrap();
    wait_until(&mut app, |world| world.get::<SerialOutput>(first).is_some());
    assert_eq!(
        app.world().get::<SerialOutput>(first),
        Some(&SerialOutput(1))
    );

    app.world_mut()
        .trigger(OperationCompleted::from_result(first, &Ok(())));
    app.update();
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), 2);

    second_release_tx.send(()).unwrap();
    wait_until(&mut app, |world| {
        world.get::<SerialOutput>(second).is_some()
    });
    assert_eq!(
        app.world().get::<SerialOutput>(second),
        Some(&SerialOutput(2))
    );
}

#[test]
#[should_panic(expected = "BlockingTaskPlugin requires JobsPlugin")]
fn blocking_task_plugin_requires_jobs_plugin_in_finish() {
    let mut app = App::new();
    app.add_plugins(BlockingTaskPlugin::<Computed>::default());
    app.finish();
}

#[test]
fn active_job_captures_tracks_in_flight_blocking_tasks() {
    let mut app = test_app();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let release_rx = Arc::new(Mutex::new(release_rx));
    let op = app
        .world_mut()
        .spawn(OperationBundle::named("capture.check"))
        .id();
    let rx = Arc::clone(&release_rx);
    app.world_mut()
        .run_system_once(
            move |runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                let started = started_tx.clone();
                let rx = Arc::clone(&rx);
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        op,
                        Lane::Short,
                        move |_| {
                            started.send(()).unwrap();
                            rx.lock()
                                .unwrap()
                                .recv_timeout(Duration::from_secs(3))
                                .unwrap();
                            Computed(9)
                        },
                    ))
                    .0
                );
            },
        )
        .unwrap();
    app.update();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let active = app
        .world_mut()
        .run_system_once(
            move |captures: Query<&OperationTarget, With<crate::Capture>>| {
                (
                    captures.iter().any(|target| target.entity() == op),
                    captures.iter().count(),
                    captures.is_empty(),
                )
            },
        )
        .unwrap();
    assert_eq!(active, (true, 1, false));
    release_tx.send(()).unwrap();
    wait_until(&mut app, |world| world.get::<Computed>(op).is_some());
    let after = app
        .world_mut()
        .run_system_once(
            move |captures: Query<&OperationTarget, With<crate::Capture>>| {
                (
                    captures.iter().any(|target| target.entity() == op),
                    captures.iter().count(),
                    captures.is_empty(),
                )
            },
        )
        .unwrap();
    assert_eq!(after, (false, 0, true));
}
