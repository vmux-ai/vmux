use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationState, OperationTarget, WakeOnAddPlugin};

use crate::blocking::{BlockingRuntime, BlockingTask, CancelToken, Lane, SpawnError};
use crate::{JobSet, JobsPlugin};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CancellationGroup(pub u64);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CancelBlockingGroup(pub CancellationGroup);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockingTaskError {
    Panicked { message: String },
    Unavailable,
}

impl fmt::Display for BlockingTaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Panicked { message } => write!(formatter, "blocking task panicked: {message}"),
            Self::Unavailable => formatter.write_str("blocking worker pool is unavailable"),
        }
    }
}

impl std::error::Error for BlockingTaskError {}

impl From<Box<dyn Any + Send>> for BlockingTaskError {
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
pub struct BlockingTaskRunning<Out: Component> {
    task: BlockingTask<Out>,
    capture: Entity,
    pub lane: Lane,
    pub group: Option<CancellationGroup>,
}

#[derive(Component)]
pub struct BlockingTaskFailed<Out: Component> {
    pub error: BlockingTaskError,
    marker: PhantomData<fn() -> Out>,
}

impl<Out: Component> Clone for BlockingTaskFailed<Out> {
    fn clone(&self) -> Self {
        Self {
            error: self.error.clone(),
            marker: PhantomData,
        }
    }
}

impl<Out: Component> fmt::Debug for BlockingTaskFailed<Out> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BlockingTaskFailed")
            .field("error", &self.error)
            .finish()
    }
}

impl<Out: Component> PartialEq for BlockingTaskFailed<Out> {
    fn eq(&self, other: &Self) -> bool {
        self.error == other.error
    }
}

impl<Out: Component> Eq for BlockingTaskFailed<Out> {}

impl<Out: Component> fmt::Display for BlockingTaskFailed<Out> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(formatter)
    }
}

impl<Out: Component> std::error::Error for BlockingTaskFailed<Out> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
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
pub struct BlockingTaskAttempt;

impl<Out, F>
    TryFrom<(
        &BlockingRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        Option<CancellationGroup>,
        F,
    )> for BlockingTaskAttempt
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (runtime, wake, commands, entity, lane, group, run): (
            &BlockingRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            Option<CancellationGroup>,
            F,
        ),
    ) -> Result<Self, Self::Error> {
        let waker = wake.map(|wake| wake.0.clone());
        let task = runtime.try_spawn_with_cancel(lane, waker, run)?;
        let (canceled, finished) = task.in_flight_flags();
        let capture = commands
            .spawn((
                OperationTarget::new(entity),
                crate::Capture,
                BlockingTaskInFlight { canceled, finished },
            ))
            .id();
        commands
            .entity(entity)
            .try_remove::<(Out, BlockingTaskFailed<Out>)>()
            .try_insert(BlockingTaskRunning {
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
        &BlockingRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        F,
    )> for BlockingTaskAttempt
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (runtime, wake, commands, entity, lane, run): (
            &BlockingRuntime,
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
pub struct BlockingTaskSpawned(pub bool);

impl<Out, F>
    From<(
        &BlockingRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        Option<CancellationGroup>,
        F,
    )> for BlockingTaskSpawned
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    fn from(
        (runtime, wake, commands, entity, lane, group, run): (
            &BlockingRuntime,
            Option<&JobWake>,
            &mut Commands<'_, '_>,
            Entity,
            Lane,
            Option<CancellationGroup>,
            F,
        ),
    ) -> Self {
        match BlockingTaskAttempt::try_from((
            runtime,
            wake,
            &mut *commands,
            entity,
            lane,
            group,
            run,
        )) {
            Ok(BlockingTaskAttempt) => Self(true),
            Err(SpawnError::Full) => Self(false),
            Err(SpawnError::Unavailable) => {
                commands
                    .entity(entity)
                    .try_remove::<(Out, BlockingTaskRunning<Out>)>()
                    .try_insert(BlockingTaskFailed::<Out> {
                        error: BlockingTaskError::Unavailable,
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
        &BlockingRuntime,
        Option<&JobWake>,
        &mut Commands<'_, '_>,
        Entity,
        Lane,
        F,
    )> for BlockingTaskSpawned
where
    Out: Component,
    F: FnOnce(CancelToken) -> Out + Send + 'static,
{
    fn from(
        (runtime, wake, commands, entity, lane, run): (
            &BlockingRuntime,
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
pub struct BlockingTaskPlugin<Out: Component>(PhantomData<fn() -> Out>);

impl<Out: Component> Plugin for BlockingTaskPlugin<Out> {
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
                WakeOnAddPlugin::<BlockingTaskFailed<Out>>::default(),
            ))
            .add_observer(wake_on_remove::<BlockingTaskRunning<Out>>)
            .add_message::<CancelBlockingGroup>()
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
            "BlockingTaskPlugin requires JobsPlugin"
        );
        assert!(
            app.world().contains_resource::<BlockingRuntime>(),
            "BlockingTaskPlugin requires BlockingRuntime"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn cancel<Out: Component>(
    mut requests: MessageReader<CancelBlockingGroup>,
    mut tasks: Query<(
        Entity,
        &mut BlockingTaskRunning<Out>,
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
        running.task.cancel();
        commands
            .entity(entity)
            .try_remove::<BlockingTaskRunning<Out>>();
        if group_canceled
            && state.is_some_and(|s| matches!(s, OperationState::Pending | OperationState::Running))
        {
            commands.entity(entity).try_insert(OperationState::Canceled);
        }
    }
}

fn collect<Out: Component>(
    mut tasks: Populated<(
        Entity,
        &mut BlockingTaskRunning<Out>,
        Option<&OperationState>,
    )>,
    mut commands: Commands,
) {
    for (entity, mut running, state) in &mut tasks {
        if state.is_some_and(|s| !matches!(s, OperationState::Pending | OperationState::Running)) {
            running.task.cancel();
            commands
                .entity(entity)
                .try_remove::<BlockingTaskRunning<Out>>();
            continue;
        }
        if !running.task.is_finished() {
            continue;
        }
        let Some(result) = running.task.poll() else {
            commands.entity(running.capture).try_despawn();
            commands
                .entity(entity)
                .try_remove::<BlockingTaskRunning<Out>>();
            continue;
        };
        commands.entity(running.capture).try_despawn();
        match result {
            Ok(output) => {
                commands
                    .entity(entity)
                    .try_remove::<(BlockingTaskRunning<Out>, BlockingTaskFailed<Out>)>()
                    .try_insert(output);
            }
            Err(panic) => {
                commands
                    .entity(entity)
                    .try_remove::<(BlockingTaskRunning<Out>, Out)>()
                    .try_insert(BlockingTaskFailed::<Out> {
                        error: BlockingTaskError::from(panic),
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
            Or<(With<Out>, With<BlockingTaskFailed<Out>>)>,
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
            .try_remove::<(Out, BlockingTaskFailed<Out>)>();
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
