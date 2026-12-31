use std::any::TypeId;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use bevy_tasks::Task;

pub use io::{AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, TaskError, TaskWake};
#[cfg(feature = "tokio")]
pub use tokio_task::{AsyncRuntime, AsyncRuntimePlugin, AsyncTaskHandle, AsyncTaskOutcome};

mod io;
#[cfg(feature = "tokio")]
mod tokio_task;

pub struct TaskPlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Send + Sync + 'static> Default for TaskPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Plugin for TaskPlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (bind_waker::<T>, collect::<T>, discard::<T>)
                .chain()
                .in_set(TaskSet::of::<T>())
                .in_set(TaskSet::default()),
        );
    }
}

#[vmux_ecs::system_set(typed)]
pub struct TaskSet(TypeId);

impl Default for TaskSet {
    fn default() -> Self {
        Self(TypeId::of::<Self>())
    }
}

#[derive(Clone)]
pub struct TaskState {
    pub id: uuid::Uuid,
    pub state: Arc<AtomicU8>,
}

impl Default for TaskState {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::nil(),
            state: Arc::new(AtomicU8::new(Self::CANCELED)),
        }
    }
}

impl TaskState {
    pub const ACTIVE: u8 = 0;
    pub const APPLIED: u8 = 1;
    pub const CANCELED: u8 = 2;
}

#[derive(Component, Clone, Default)]
pub struct TaskToken(pub TaskState);

impl Deref for TaskToken {
    type Target = TaskState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Component)]
#[require(TaskToken, TaskWaker)]
#[component(on_insert = bind::<T>)]
pub struct AsyncTask<T: Send + Sync + 'static> {
    task: Option<Task<T>>,
    token: TaskState,
}

#[derive(Component, Default)]
#[component(on_insert = wake)]
pub struct TaskWaker(pub Option<Waker>);

impl From<Waker> for TaskWaker {
    fn from(waker: Waker) -> Self {
        Self(Some(waker))
    }
}

fn wake(world: DeferredWorld, context: HookContext) {
    if let Some(waker) = world
        .get::<TaskWaker>(context.entity)
        .and_then(|waker| waker.0.as_ref())
    {
        waker.wake_by_ref();
    }
}

impl<T: Send + Sync + 'static> From<Task<T>> for AsyncTask<T> {
    fn from(task: Task<T>) -> Self {
        Self {
            task: Some(task),
            token: TaskState {
                id: uuid::Uuid::new_v4(),
                state: Arc::new(AtomicU8::new(TaskState::ACTIVE)),
            },
        }
    }
}

impl<T: Send + Sync + 'static> Drop for AsyncTask<T> {
    fn drop(&mut self) {
        if self.task.is_some() {
            let _ = self.token.state.compare_exchange(
                TaskState::ACTIVE,
                TaskState::CANCELED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }
}

fn bind<T: Send + Sync + 'static>(mut world: DeferredWorld, context: HookContext) {
    let Some(token) = world
        .get::<AsyncTask<T>>(context.entity)
        .map(|task| task.token.clone())
    else {
        return;
    };
    if let Some(mut current) = world.get_mut::<TaskToken>(context.entity) {
        let _ = current.state.compare_exchange(
            TaskState::ACTIVE,
            TaskState::CANCELED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        current.0 = token;
    }
    let fallback = world.get_resource::<TaskWake>().map(|wake| wake.0.clone());
    if let Some(mut waker) = world.get_mut::<TaskWaker>(context.entity) {
        if waker.0.is_none()
            && let Some(fallback) = fallback
        {
            fallback.wake_by_ref();
            waker.0 = Some(fallback);
        } else if let Some(existing) = waker.0.as_ref() {
            existing.wake_by_ref();
        }
    }
}

#[derive(Component)]
pub struct TaskOutcome<T: Send + Sync + 'static> {
    pub token: TaskState,
    pub value: Option<Result<T, TaskFailure>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskFailure {
    Panicked,
}

impl fmt::Display for TaskFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Panicked => formatter.write_str("asynchronous task panicked"),
        }
    }
}

pub struct TaskApply<T: Send + Sync + 'static, C: Command<Out = ()>> {
    entity: Entity,
    token: TaskState,
    command: C,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static, C: Command<Out = ()>> From<(Entity, &TaskOutcome<T>, C)>
    for TaskApply<T, C>
{
    fn from((entity, result, command): (Entity, &TaskOutcome<T>, C)) -> Self {
        Self {
            entity,
            token: result.token.clone(),
            command,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static, C: Command<Out = ()>> Command for TaskApply<T, C> {
    type Out = ();

    fn apply(self, world: &mut World) -> Self::Out {
        let Some(current) = world.get::<TaskToken>(self.entity) else {
            return;
        };
        if self.token.id != current.id
            || self
                .token
                .state
                .compare_exchange(
                    TaskState::ACTIVE,
                    TaskState::APPLIED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
        {
            return;
        }
        if world
            .get::<TaskOutcome<T>>(self.entity)
            .is_some_and(|result| result.token.id == self.token.id)
        {
            world.entity_mut(self.entity).remove::<TaskOutcome<T>>();
        }
        self.command.apply(world);
    }
}

struct Completion<T: Send + Sync + 'static> {
    entity: Entity,
    token: TaskState,
    value: Result<T, TaskFailure>,
}

impl<T: Send + Sync + 'static> Command for Completion<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(task) = world.get::<AsyncTask<T>>(self.entity) else {
            return;
        };
        if task.token.id != self.token.id {
            return;
        }
        let Some(current) = world.get::<TaskToken>(self.entity) else {
            world.entity_mut(self.entity).remove::<AsyncTask<T>>();
            return;
        };
        if self.token.id != current.id
            || self.token.state.load(Ordering::Acquire) != TaskState::ACTIVE
        {
            world.entity_mut(self.entity).remove::<AsyncTask<T>>();
            return;
        }
        world
            .entity_mut(self.entity)
            .remove::<AsyncTask<T>>()
            .insert(TaskOutcome {
                token: self.token,
                value: Some(self.value),
            });
    }
}

struct Discard<T: Send + Sync + 'static> {
    entity: Entity,
    token: TaskState,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Command for Discard<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world
            .get::<TaskOutcome<T>>(self.entity)
            .is_some_and(|result| result.token.id == self.token.id)
        {
            world.entity_mut(self.entity).remove::<TaskOutcome<T>>();
        }
        if world
            .get::<AsyncTask<T>>(self.entity)
            .is_some_and(|task| task.token.id == self.token.id)
        {
            world.entity_mut(self.entity).remove::<AsyncTask<T>>();
        }
    }
}

fn bind_waker<T: Send + Sync + 'static>(
    If(wake): If<Res<TaskWake>>,
    mut wakers: Populated<&mut TaskWaker, With<AsyncTask<T>>>,
) {
    for mut waker in &mut wakers {
        if waker.0.is_none() {
            let bound = wake.0.clone();
            bound.wake_by_ref();
            waker.0 = Some(bound);
        }
    }
}

fn collect<T: Send + Sync + 'static>(
    mut tasks: Populated<(Entity, &mut AsyncTask<T>)>,
    tokens: Query<&TaskToken>,
    wakers: Query<&TaskWaker>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut tasks {
        let Ok(current) = tokens.get(entity) else {
            commands.queue(Discard::<T> {
                entity,
                token: pending.token.clone(),
                marker: PhantomData,
            });
            continue;
        };
        if pending.token.id != current.id
            || pending.token.state.load(Ordering::Acquire) != TaskState::ACTIVE
        {
            commands.queue(Discard::<T> {
                entity,
                token: pending.token.clone(),
                marker: PhantomData,
            });
            continue;
        }
        let Some(task) = pending.task.as_mut() else {
            continue;
        };
        let waker = wakers
            .get(entity)
            .ok()
            .and_then(|waker| waker.0.as_ref())
            .unwrap_or(Waker::noop());
        let mut context = Context::from_waker(waker);
        let value = match catch_unwind(AssertUnwindSafe(|| Pin::new(task).poll(&mut context))) {
            Ok(Poll::Ready(value)) => Ok(value),
            Ok(Poll::Pending) => continue,
            Err(_) => Err(TaskFailure::Panicked),
        };
        pending.task.take();
        commands.queue(Completion {
            entity,
            token: pending.token.clone(),
            value,
        });
        waker.wake_by_ref();
    }
}

fn discard<T: Send + Sync + 'static>(
    results: Populated<(Entity, &TaskOutcome<T>)>,
    tokens: Query<&TaskToken>,
    mut commands: Commands,
) {
    for (entity, result) in &results {
        if !tokens
            .get(entity)
            .is_ok_and(|current| result.token.id == current.id)
            || result.token.state.load(Ordering::Acquire) != TaskState::ACTIVE
        {
            commands.queue(Discard::<T> {
                entity,
                token: result.token.clone(),
                marker: PhantomData,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::task::Wake;
    use std::thread;
    use std::time::{Duration, Instant};

    use bevy_tasks::futures_lite::future;
    use bevy_tasks::{TaskPool, TaskPoolBuilder};

    use super::*;

    #[derive(Resource, Default)]
    struct Applied(Vec<u32>);

    struct Append(u32);

    impl Command for Append {
        type Out = ();

        fn apply(self, world: &mut World) {
            world.resource_mut::<Applied>().0.push(self.0);
        }
    }

    struct Fixture {
        app: App,
        pool: TaskPool,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(TaskPlugin::<u32>::default())
                .init_resource::<Applied>();
            Self {
                app,
                pool: TaskPoolBuilder::new().num_threads(1).build(),
            }
        }

        fn start(&mut self, value: u32) -> Entity {
            self.app
                .world_mut()
                .spawn(AsyncTask::from(self.pool.spawn(async move { value })))
                .id()
        }

        fn ready(&mut self, entity: Entity) {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                self.app.update();
                if self.app.world().get::<TaskOutcome<u32>>(entity).is_some() {
                    return;
                }
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
        }

        fn command(&mut self, entity: Entity) -> TaskApply<u32, Append> {
            let mut result = self
                .app
                .world_mut()
                .get_mut::<TaskOutcome<u32>>(entity)
                .unwrap();
            let value = result.value.take().unwrap().unwrap();
            TaskApply::from((entity, &*result, Append(value)))
        }
    }

    #[test]
    fn replacing_a_task_rejects_a_previously_collected_result_at_the_commit_boundary() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        fixture.ready(entity);
        let previous = fixture.command(entity);
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(AsyncTask::from(fixture.pool.spawn(async { 2u32 })));
        fixture.app.world_mut().commands().queue(previous);
        fixture.app.world_mut().flush();
        assert!(fixture.app.world().resource::<Applied>().0.is_empty());
        fixture.ready(entity);
        let latest = fixture.command(entity);
        fixture.app.world_mut().commands().queue(latest);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [2]);
    }

    #[test]
    fn cancellation_after_collection_prevents_result_application() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        fixture.ready(entity);
        let result = fixture.command(entity);
        let _ = fixture
            .app
            .world()
            .get::<TaskToken>(entity)
            .unwrap()
            .state
            .compare_exchange(
                TaskState::ACTIVE,
                TaskState::CANCELED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        fixture.app.update();
        assert!(fixture.app.world().resource::<Applied>().0.is_empty());
        assert!(
            fixture
                .app
                .world()
                .get::<TaskOutcome<u32>>(entity)
                .is_none()
        );
    }

    #[test]
    fn a_result_can_be_claimed_once_even_if_two_commands_share_its_token() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        fixture.ready(entity);
        let mut result = fixture
            .app
            .world_mut()
            .get_mut::<TaskOutcome<u32>>(entity)
            .unwrap();
        let value = result.value.take().unwrap().unwrap();
        let first = TaskApply::from((entity, &*result, Append(value)));
        let second = TaskApply::from((entity, &*result, Append(2)));
        fixture.app.world_mut().commands().queue(first);
        fixture.app.world_mut().commands().queue(second);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [1]);
    }

    #[test]
    fn removing_the_owner_discards_a_collected_result() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        fixture.ready(entity);
        let result = fixture.command(entity);
        fixture.app.world_mut().entity_mut(entity).despawn();
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        assert!(fixture.app.world().resource::<Applied>().0.is_empty());
    }

    #[test]
    fn a_panicking_task_becomes_a_failure_and_does_not_stop_following_work() {
        let mut fixture = Fixture::new();
        let entity = fixture
            .app
            .world_mut()
            .spawn(AsyncTask::from(fixture.pool.spawn::<u32>(async {
                panic!("task failure");
            })))
            .id();
        fixture.ready(entity);
        assert_eq!(
            fixture
                .app
                .world_mut()
                .get_mut::<TaskOutcome<u32>>(entity)
                .unwrap()
                .value
                .take(),
            Some(Err(TaskFailure::Panicked))
        );
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(AsyncTask::from(fixture.pool.spawn(async { 3u32 })));
        fixture.ready(entity);
        let result = fixture.command(entity);
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [3]);
    }

    struct Notify(mpsc::SyncSender<()>);

    impl Wake for Notify {
        fn wake(self: Arc<Self>) {
            let _ = self.0.try_send(());
        }

        fn wake_by_ref(self: &Arc<Self>) {
            let _ = self.0.try_send(());
        }
    }

    #[test]
    fn registration_and_completion_wake_the_consumer_without_an_input_frame() {
        let mut fixture = Fixture::new();
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let (wake_tx, wake_rx) = mpsc::sync_channel(1);
        let entity = fixture
            .app
            .world_mut()
            .spawn((
                AsyncTask::from(fixture.pool.spawn(async move {
                    release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                    4u32
                })),
                TaskWaker::from(Waker::from(Arc::new(Notify(wake_tx)))),
            ))
            .id();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            fixture
                .app
                .world()
                .get::<TaskOutcome<u32>>(entity)
                .is_none()
        );
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<TaskOutcome<u32>>(entity)
                .is_none()
        );
        release_tx.send(()).unwrap();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        fixture.app.update();
        let result = fixture.command(entity);
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [4]);
    }

    #[test]
    fn binding_a_waker_after_insertion_requests_the_first_collection_pass() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        let (wake_tx, wake_rx) = mpsc::sync_channel(1);
        let waker = Waker::from(Arc::new(Notify(wake_tx)));
        waker.wake_by_ref();
        fixture
            .app
            .world_mut()
            .get_mut::<TaskWaker>(entity)
            .unwrap()
            .0 = Some(waker);
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        fixture.ready(entity);
        let result = fixture.command(entity);
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [1]);
    }

    struct DropNotice(mpsc::SyncSender<()>);

    #[test]
    fn replacing_a_task_with_a_bound_waker_requests_collection_before_polling() {
        let mut fixture = Fixture::new();
        let entity = fixture.start(1);
        fixture.ready(entity);
        let (wake_tx, wake_rx) = mpsc::sync_channel(1);
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(TaskWaker::from(Waker::from(Arc::new(Notify(wake_tx)))));
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(AsyncTask::from(fixture.pool.spawn(async { 2u32 })));
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        fixture.ready(entity);
        let result = fixture.command(entity);
        fixture.app.world_mut().commands().queue(result);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.app.world().resource::<Applied>().0, [2]);
    }

    impl Drop for DropNotice {
        fn drop(&mut self) {
            let _ = self.0.try_send(());
        }
    }

    #[test]
    fn removing_a_pending_task_owner_cancels_and_releases_its_future() {
        let mut fixture = Fixture::new();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (released_tx, released_rx) = mpsc::sync_channel(1);
        let task = fixture.pool.spawn(async move {
            let _notice = DropNotice(released_tx);
            started_tx.send(()).unwrap();
            future::pending::<u32>().await
        });
        let entity = fixture.app.world_mut().spawn(AsyncTask::from(task)).id();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let token = fixture
            .app
            .world()
            .get::<TaskToken>(entity)
            .unwrap()
            .clone();
        fixture.app.world_mut().entity_mut(entity).despawn();
        released_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(token.state.load(Ordering::Acquire), TaskState::CANCELED);
        assert!(fixture.app.world().resource::<Applied>().0.is_empty());
    }
}
