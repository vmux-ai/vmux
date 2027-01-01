use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::{
    Operation, OperationBundle, OperationCompleted, OperationError, OperationState, OperationTarget,
};
use vmux_app::job::worker::{WorkerPool, WorkerRuntime, WorkerTask};
use vmux_app::job::{
    WorkerTaskSpawned, CancelToken, JobWake, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning, JobSet,
    JobsPlugin, Lane,
};

struct RenamePlugin;

impl Plugin for RenamePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            VmuxEcsPlugin,
            JobsPlugin,
            WorkerTaskPlugin::<RenameOutcome>::default(),
        ))
        .add_message::<Commit>()
        .add_message::<Reparent>()
        .add_systems(Update, submit_rename.in_set(JobSet::Submit))
        .add_systems(Update, (reparent, commit).chain().in_set(JobSet::Apply));
    }
}

#[derive(Component, Clone)]
struct PendingRename(String);

#[derive(Component)]
struct SubmittedOwner(Entity);

#[derive(Component)]
struct RenameOutcome(Result<String, String>);

#[derive(Message)]
struct Commit(Entity);

#[derive(Message)]
struct Reparent {
    operation: Entity,
    parent: Entity,
}

fn submit_rename(
    pending: Query<
        (Entity, &ChildOf, &PendingRename, &OperationState),
        Without<WorkerTaskRunning<RenameOutcome>>,
    >,
    runtime: Res<WorkerRuntime>, wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let raw = request.0.clone();
        if WorkerTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Short, move |_| {
            let name = raw.trim();
            if name == "panic" {
                panic!("worker panic");
            }
            if name.is_empty() {
                return RenameOutcome(Err("empty name".to_string()));
            }
            RenameOutcome(Ok(name.to_string()))
        })).0 {
            commands
                .entity(entity)
                .remove::<PendingRename>()
                .insert((SubmittedOwner(parent.parent()), OperationState::Running));
        }
    }
}

fn reparent(mut requests: MessageReader<Reparent>, mut commands: Commands) {
    for request in requests.read() {
        commands
            .entity(request.operation)
            .insert(ChildOf(request.parent));
    }
}

fn commit(
    mut requests: MessageReader<Commit>,
    results: Query<(
        &ChildOf,
        &SubmittedOwner,
        Option<&RenameOutcome>,
        Option<&WorkerTaskFailed<RenameOutcome>>,
        &OperationState,
    )>,
    mut names: Query<&mut Name>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((owner, submitted_owner, outcome, failed, state)) = results.get(request.0) else {
            continue;
        };
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if submitted_owner.0 != owner.parent() {
            commands.entity(request.0).insert(OperationState::Canceled);
            continue;
        }
        let result = match (outcome, failed) {
            (Some(RenameOutcome(Ok(name))), _) => {
                *names.get_mut(owner.parent()).unwrap() = Name::new(name.clone());
                Ok(())
            }
            (Some(RenameOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(error)) => Err(error.error.to_string()),
            (None, None) => continue,
        };
        commands.trigger(OperationCompleted {
            entity: request.0,
            result,
        });
    }
}

struct Consumer {
    app: App,
    owner: Entity,
}

impl Consumer {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(RenamePlugin);
        let owner = app.world_mut().spawn(Name::new("Original")).id();
        Self { app, owner }
    }

    fn submit(&mut self, name: &str) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("rename").unwrap(),
                PendingRename(name.into()),
                ChildOf(self.owner),
            ))
            .id()
    }

    fn result(&mut self, entity: Entity) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            let done = self.app.world().get::<RenameOutcome>(entity).is_some()
                || self
                    .app
                    .world()
                    .get::<WorkerTaskFailed<RenameOutcome>>(entity)
                    .is_some();
            if done {
                return;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    fn commit(&mut self, entity: Entity) {
        self.app.world_mut().write_message(Commit(entity));
        self.app.update();
    }
}

#[test]
fn successful_work_waits_for_domain_commit_and_releases_its_payload_afterward() {
    let mut consumer = Consumer::new();
    let operation = consumer.submit("Updated");
    consumer.result(operation);
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Original"
    );
    consumer.commit(operation);
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Updated"
    );
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
    assert!(
        consumer
            .app
            .world()
            .get::<RenameOutcome>(operation)
            .is_none()
    );
    assert!(consumer.app.world().get::<Operation>(operation).is_some());
}

#[test]
fn a_domain_failure_does_not_become_success_when_the_worker_returns() {
    let mut consumer = Consumer::new();
    let operation = consumer.submit("");
    consumer.result(operation);
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    consumer.commit(operation);
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Original"
    );
}

#[test]
fn full_lanes_retry_requests_when_capacity_returns() {
    let mut consumer = Consumer::new();
    let runtime = WorkerRuntime::from((
        WorkerPool::from(("bounded", 1, 1)),
        WorkerPool::from(("long", 1, 1)),
        WorkerPool::from(("process", 1, 1)),
    ));
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let running = WorkerTask::try_from((&runtime.0, Lane::Short, None, move || {
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }))
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let queued = WorkerTask::try_from((&runtime.0, Lane::Short, None, || ())).unwrap();
    consumer.app.insert_resource(runtime);
    let operation = consumer.submit("After backpressure");
    consumer.app.update();
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Pending)
    );
    assert!(
        consumer
            .app
            .world()
            .get::<PendingRename>(operation)
            .is_some()
    );
    release_tx.send(()).unwrap();
    consumer.result(operation);
    consumer.commit(operation);
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "After backpressure"
    );
    drop((running, queued));
}

#[derive(Component)]
struct HeldOutcome;

struct HeldConsumer {
    app: App,
    owner: Entity,
    operation: Entity,
    release: mpsc::SyncSender<()>,
    completed: mpsc::Receiver<bool>,
}

impl HeldConsumer {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            VmuxEcsPlugin,
            JobsPlugin,
            WorkerTaskPlugin::<HeldOutcome>::default(),
        ));
        let owner = app.world_mut().spawn(Name::new("Original")).id();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let (completed_tx, completed_rx) = mpsc::sync_channel(1);
        let release_rx = Arc::new(Mutex::new(release_rx));
        let operation = app
            .world_mut()
            .spawn((OperationBundle::try_new("held").unwrap().running(), ChildOf(owner)))
            .id();
        bevy_ecs::system::RunSystemOnce::run_system_once(
            app.world_mut(),
            move |runtime: Res<WorkerRuntime>, wake: Option<Res<JobWake>>, mut commands: Commands| {
                let started = started_tx.clone();
                let release = Arc::clone(&release_rx);
                let completed = completed_tx.clone();
                assert!(WorkerTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, operation, Lane::Short, move |cancel: CancelToken| {
                    started.send(()).unwrap();
                    release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                    completed.send(bool::from(&cancel)).unwrap();
                    HeldOutcome
                })).0);
            },
        )
        .unwrap();
        app.update();
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        Self {
            app,
            owner,
            operation,
            release: release_tx,
            completed: completed_rx,
        }
    }

    fn finish(&mut self) -> bool {
        self.release.send(()).unwrap();
        let canceled = self.completed.recv_timeout(Duration::from_secs(3)).unwrap();
        self.app.update();
        assert!(
            self.app
                .world()
                .get::<HeldOutcome>(self.operation)
                .is_none()
        );
        canceled
    }
}

#[test]
fn owner_removal_cancels_running_work() {
    let mut consumer = HeldConsumer::new();
    consumer
        .app
        .world_mut()
        .entity_mut(consumer.owner)
        .despawn();
    assert!(consumer.app.world().get_entity(consumer.operation).is_err());
    assert!(consumer.finish());
}

#[test]
fn target_removal_preserves_accepted_work_until_domain_commit() {
    let mut consumer = Consumer::new();
    let target = consumer.app.world_mut().spawn_empty().id();
    let operation = consumer.submit("Committed without the view");
    consumer
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(OperationTarget::new(target));
    consumer.app.update();
    consumer.app.world_mut().entity_mut(target).despawn();
    consumer.result(operation);
    consumer.commit(operation);
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Committed without the view"
    );
}

#[test]
fn canceling_a_published_result_refuses_a_late_domain_commit() {
    let mut consumer = Consumer::new();
    let operation = consumer.submit("Canceled");
    consumer.result(operation);
    consumer
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(OperationState::Canceled);
    consumer.commit(operation);
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Original"
    );
    assert!(
        consumer
            .app
            .world()
            .get::<RenameOutcome>(operation)
            .is_none()
    );
}

#[test]
fn application_checks_captured_ownership_when_reparenting_happens_in_the_apply_frame() {
    let mut consumer = Consumer::new();
    let operation = consumer.submit("Stale");
    consumer.result(operation);
    let replacement = consumer
        .app
        .world_mut()
        .spawn(Name::new("Replacement"))
        .id();
    consumer.app.world_mut().write_message(Reparent {
        operation,
        parent: replacement,
    });
    consumer.commit(operation);
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(replacement)
            .unwrap()
            .as_str(),
        "Replacement"
    );
    assert_eq!(
        consumer
            .app
            .world()
            .get::<Name>(consumer.owner)
            .unwrap()
            .as_str(),
        "Original"
    );
    assert_eq!(
        consumer.app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn worker_panics_and_unavailable_lanes_publish_failures_for_domain_completion() {
    for unavailable in [false, true] {
        let mut consumer = Consumer::new();
        if unavailable {
            consumer.app.insert_resource(WorkerRuntime::from((
                WorkerPool::from(("unavailable", 0, 1)),
                WorkerPool::from(("long", 0, 1)),
                WorkerPool::from(("process", 0, 1)),
            )));
        }
        let operation = consumer.submit("panic");
        consumer.result(operation);
        let expected = if unavailable {
            "blocking worker pool is unavailable"
        } else {
            "worker panic"
        };
        let failed = consumer
            .app
            .world()
            .get::<WorkerTaskFailed<RenameOutcome>>(operation)
            .unwrap();
        assert!(
            failed.error.to_string().contains(expected),
            "unexpected error: {}",
            failed.error
        );
        consumer.commit(operation);
        assert_eq!(
            consumer.app.world().get::<OperationState>(operation),
            Some(&OperationState::Failed)
        );
        assert!(
            consumer
                .app
                .world()
                .get::<OperationError>(operation)
                .unwrap()
                .0
                .contains(expected)
        );
    }
}
