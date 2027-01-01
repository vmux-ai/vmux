use std::any::Any;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationState, OperationTarget, WakeOnAddPlugin};

use crate::worker::{CancelToken, Lane, SpawnError, WorkerRuntime, WorkerTask};
use crate::{JobSet, JobsPlugin};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CancellationGroup(pub u64);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CancelWorkerGroup(pub CancellationGroup);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerTaskError {
    Panicked { message: String },
    Unavailable,
}

impl fmt::Display for WorkerTaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Panicked { message } => write!(formatter, "blocking task panicked: {message}"),
            Self::Unavailable => formatter.write_str("blocking worker pool is unavailable"),
        }
    }
}

impl Error for WorkerTaskError {}

impl From<Box<dyn Any + Send>> for WorkerTaskError {
    fn from(payload: Box<dyn Any + Send>) -> Self {
        let message = if let Some(message) = payload.downcast_ref::<String>() {
            message.clone()
        } else if let Some(message) = payload.downcast_ref::<&str>() {
            (*message).to_string()
        } else {
            "blocking task panicked".to_string()
        };
        Self::Panicked { message }
    }
}

#[derive(Component)]
pub struct WorkerTaskRunning<Out: Component> {
    task: WorkerTask<Out>,
    capture: Entity,
    pub lane: Lane,
    pub group: Option<CancellationGroup>,
}

#[derive(Component)]
pub struct WorkerTaskFailed<Out: Component> {
    pub error: WorkerTaskError,
    marker: PhantomData<fn() -> Out>,
}

impl<Out: Component> Clone for WorkerTaskFailed<Out> {
    fn clone(&self) -> Self {
        Self {
            error: self.error.clone(),
            marker: PhantomData,
        }
    }
}

impl<Out: Component> fmt::Debug for WorkerTaskFailed<Out> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkerTaskFailed")
            .field("error", &self.error)
            .finish()
    }
}

impl<Out: Component> PartialEq for WorkerTaskFailed<Out> {
    fn eq(&self, other: &Self) -> bool {
        self.error == other.error
    }
}

impl<Out: Component> Eq for WorkerTaskFailed<Out> {}

impl<Out: Component> fmt::Display for WorkerTaskFailed<Out> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(formatter)
    }
}

impl<Out: Component> Error for WorkerTaskFailed<Out> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.error)
    }
}

#[derive(Component)]
pub(crate) struct BlockingTaskInFlight {
    canceled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
}

#[derive(Resource)]
struct RegisteredBlockingTask<Out: Component>(PhantomData<fn() -> Out>);

#[derive(Resource)]
struct RegisteredInFlightTasks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerTaskAttempt;

impl<Out, F>
    TryFrom<(
        &WorkerRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        Option<CancellationGroup>,
        F,
    )> for WorkerTaskAttempt
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (runtime, wake, commands, entity, lane, group, run): (
            &WorkerRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            Option<CancellationGroup>,
            F,
        ),
    ) -> Result<Self, Self::Error> {
        let waker = wake.map(|wake| wake.0.clone());
        let task = WorkerTask::try_from((&runtime.0, lane, waker, run, true))?;
        let canceled = Arc::clone(&task.guard.canceled);
        let finished = Arc::clone(&task.finished);
        let capture = commands
            .spawn((
                OperationTarget::new(entity),
                crate::Capture,
                BlockingTaskInFlight { canceled, finished },
            ))
            .id();
        commands
            .entity(entity)
            .try_remove::<(Out, WorkerTaskFailed<Out>)>()
            .try_insert(WorkerTaskRunning {
                task,
                capture,
                lane,
                group,
            });
        if let Some(wake) = wake {
            wake.0.wake_by_ref();
        }
        Ok(Self)
    }
}

impl<Out, F>
    TryFrom<(
        &WorkerRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        F,
    )> for WorkerTaskAttempt
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (runtime, wake, commands, entity, lane, run): (
            &WorkerRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            F,
        ),
    ) -> Result<Self, Self::Error> {
        Self::try_from((runtime, wake, commands, entity, lane, None, run))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerTaskSpawned(pub bool);

impl<Out, F>
    From<(
        &WorkerRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        Option<CancellationGroup>,
        F,
    )> for WorkerTaskSpawned
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    fn from(
        (runtime, wake, commands, entity, lane, group, run): (
            &WorkerRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            Option<CancellationGroup>,
            F,
        ),
    ) -> Self {
        match WorkerTaskAttempt::try_from((runtime, wake, &mut *commands, entity, lane, group, run))
        {
            Ok(WorkerTaskAttempt) => Self(true),
            Err(SpawnError::Full) => Self(false),
            Err(SpawnError::Unavailable) => {
                commands
                    .entity(entity)
                    .try_remove::<(Out, WorkerTaskRunning<Out>)>()
                    .try_insert(WorkerTaskFailed::<Out> {
                        error: WorkerTaskError::Unavailable,
                        marker: PhantomData,
                    });
                if let Some(wake) = wake {
                    wake.0.wake_by_ref();
                }
                Self(true)
            }
        }
    }
}

impl<Out, F>
    From<(
        &WorkerRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        F,
    )> for WorkerTaskSpawned
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    fn from(
        (runtime, wake, commands, entity, lane, run): (
            &WorkerRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            F,
        ),
    ) -> Self {
        Self::from((runtime, wake, commands, entity, lane, None, run))
    }
}

#[vmux_ecs::phantom_default]
pub struct WorkerTaskPlugin<Out: Component>(PhantomData<fn() -> Out>);

impl<Out: Component> Plugin for WorkerTaskPlugin<Out> {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<RegisteredInFlightTasks>() {
            app.insert_resource(RegisteredInFlightTasks)
                .configure_sets(
                    Update,
                    (JobSet::Submit, JobSet::Collect, JobSet::Apply).chain(),
                )
                .add_systems(
                    Update,
                    retire_in_flight
                        .after(JobSet::Collect)
                        .before(JobSet::Apply),
                )
                .add_observer(wake_on_remove::<BlockingTaskInFlight>)
                .add_systems(PostUpdate, retire_in_flight.in_set(JobSet::Cleanup));
        }
        if app
            .world()
            .contains_resource::<RegisteredBlockingTask<Out>>()
        {
            return;
        }
        app.insert_resource(RegisteredBlockingTask::<Out>(PhantomData))
            .add_plugins((
                WakeOnAddPlugin::<Out>::default(),
                WakeOnAddPlugin::<WorkerTaskFailed<Out>>::default(),
            ))
            .add_observer(wake_on_remove::<WorkerTaskRunning<Out>>)
            .add_message::<CancelWorkerGroup>()
            .add_systems(Update, cancel::<Out>.in_set(JobSet::Submit))
            .add_systems(Update, collect::<Out>.in_set(JobSet::Collect))
            .add_systems(
                PostUpdate,
                (cancel::<Out>, cleanup::<Out>)
                    .chain()
                    .in_set(JobSet::Cleanup),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<JobsPlugin>(),
            "WorkerTaskPlugin requires JobsPlugin"
        );
        assert!(
            app.world().contains_resource::<WorkerRuntime>(),
            "WorkerTaskPlugin requires WorkerRuntime"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn cancel<Out: Component>(
    mut requests: MessageReader<CancelWorkerGroup>,
    mut tasks: Query<(
        Entity,
        &mut WorkerTaskRunning<Out>,
        Option<&CancellationGroup>,
        Option<&OperationState>,
    )>,
    mut commands: Commands,
) {
    let groups: Vec<CancellationGroup> = requests.read().map(|request| request.0).collect();
    for (entity, mut running, entity_group, state) in &mut tasks {
        let state_terminal =
            state.is_some_and(|s| !matches!(s, OperationState::Pending | OperationState::Running));
        let group_canceled = !groups.is_empty()
            && [running.group, entity_group.copied()]
                .into_iter()
                .flatten()
                .any(|group| groups.contains(&group));
        if !state_terminal && !group_canceled {
            continue;
        }
        let () = (&mut running.task).into();
        commands
            .entity(entity)
            .try_remove::<WorkerTaskRunning<Out>>();
        if group_canceled
            && state.is_some_and(|s| matches!(s, OperationState::Pending | OperationState::Running))
        {
            commands.entity(entity).try_insert(OperationState::Canceled);
        }
    }
}

fn collect<Out: Component>(
    mut tasks: Populated<(Entity, &mut WorkerTaskRunning<Out>, Option<&OperationState>)>,
    mut commands: Commands,
) {
    for (entity, mut running, state) in &mut tasks {
        if state.is_some_and(|s| !matches!(s, OperationState::Pending | OperationState::Running)) {
            let () = (&mut running.task).into();
            commands
                .entity(entity)
                .try_remove::<WorkerTaskRunning<Out>>();
            continue;
        }
        if !bool::from(&running.task) {
            continue;
        }
        let Some(result) = running.task.next() else {
            commands.entity(running.capture).try_despawn();
            commands
                .entity(entity)
                .try_remove::<WorkerTaskRunning<Out>>();
            continue;
        };
        commands.entity(running.capture).try_despawn();
        match result {
            Ok(output) => {
                commands
                    .entity(entity)
                    .try_remove::<(WorkerTaskRunning<Out>, WorkerTaskFailed<Out>)>()
                    .try_insert(output);
            }
            Err(panic) => {
                commands
                    .entity(entity)
                    .try_remove::<(WorkerTaskRunning<Out>, Out)>()
                    .try_insert(WorkerTaskFailed::<Out> {
                        error: WorkerTaskError::from(panic),
                        marker: PhantomData,
                    });
            }
        }
    }
}

fn cleanup<Out: Component>(
    tasks: Populated<
        (Entity, &OperationState),
        (
            With<Operation>,
            Or<(With<Out>, With<WorkerTaskFailed<Out>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, state) in &tasks {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(entity)
            .try_remove::<(Out, WorkerTaskFailed<Out>)>();
    }
}

fn wake_on_remove<T: Component>(_: On<Remove<T>>, If(wake): If<Res<JobWake>>) {
    wake.0.wake_by_ref();
}

fn retire_in_flight(tasks: Populated<(Entity, &BlockingTaskInFlight)>, mut commands: Commands) {
    for (entity, in_flight) in &tasks {
        if in_flight.canceled.load(Ordering::Acquire) && in_flight.finished.load(Ordering::Acquire)
        {
            commands.entity(entity).try_despawn();
        }
    }
}
