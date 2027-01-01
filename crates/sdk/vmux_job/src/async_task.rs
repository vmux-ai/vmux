use std::any::Any;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use crate::worker::{CancelToken, Lane, SpawnError, WorkerRuntime, WorkerTask};

#[vmux_ecs::system_set]
pub enum AsyncTaskSet {
    Start,
    Poll,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingAsyncTask<Req: Send + Sync + 'static> {
    pub request: Req,
    pub lane: Lane,
}

impl<Req: Send + Sync + 'static> From<Req> for PendingAsyncTask<Req> {
    fn from(request: Req) -> Self {
        Self {
            request,
            lane: Lane::Short,
        }
    }
}

#[derive(Component)]
pub struct RunningAsyncTask<Out: Send + Sync + 'static, Err: Send + Sync + 'static> {
    task: WorkerTask<Result<Out, Err>>,
    pub lane: Lane,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AsyncTaskCompleted<Out: Send + Sync + 'static>(pub Out);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AsyncTaskError<Err> {
    Failed(Err),
    Panicked { message: String },
    Unavailable,
}

impl<Err: fmt::Display> fmt::Display for AsyncTaskError<Err> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(error) => error.fmt(formatter),
            Self::Panicked { message } => write!(formatter, "async task panicked: {message}"),
            Self::Unavailable => formatter.write_str("async worker pool is unavailable"),
        }
    }
}

impl<Err: fmt::Display + fmt::Debug> Error for AsyncTaskError<Err> {}

impl<Err> From<Box<dyn Any + Send>> for AsyncTaskError<Err> {
    fn from(payload: Box<dyn Any + Send>) -> Self {
        let message = if let Some(message) = payload.downcast_ref::<String>() {
            message.clone()
        } else if let Some(message) = payload.downcast_ref::<&str>() {
            (*message).to_string()
        } else {
            "async task panicked".to_string()
        };
        Self::Panicked { message }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AsyncTaskFailed<Err: Send + Sync + 'static> {
    pub error: AsyncTaskError<Err>,
}

#[derive(Resource)]
struct AsyncTaskRegistered<Req, Out, Err>(PhantomData<fn(Req) -> Result<Out, Err>>);

pub struct AsyncTaskPlugin<Req, Out, Err>
where
    Req: Send + Sync + 'static,
    Out: Send + Sync + 'static,
    Err: Send + Sync + 'static,
{
    run: fn(Req, CancelToken) -> Result<Out, Err>,
    marker: PhantomData<fn(Req) -> Result<Out, Err>>,
}

impl<Req, Out, Err> AsyncTaskPlugin<Req, Out, Err>
where
    Req: Send + Sync + 'static,
    Out: Send + Sync + 'static,
    Err: Send + Sync + 'static,
{
    pub fn new(run: fn(Req, CancelToken) -> Result<Out, Err>) -> Self {
        Self {
            run,
            marker: PhantomData,
        }
    }
}

impl<Req, Out, Err> Plugin for AsyncTaskPlugin<Req, Out, Err>
where
    Req: Clone + Send + Sync + 'static,
    Out: Send + Sync + 'static,
    Err: Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<AsyncTaskRegistered<Req, Out, Err>>()
        {
            return;
        }
        let run = self.run;
        app.init_resource::<WorkerRuntime>()
            .insert_resource(AsyncTaskRegistered::<Req, Out, Err>(PhantomData))
            .configure_sets(Update, (AsyncTaskSet::Start, AsyncTaskSet::Poll).chain())
            .add_observer(wake_on_add::<PendingAsyncTask<Req>>)
            .add_observer(wake_on_remove::<RunningAsyncTask<Out, Err>>)
            .add_systems(
                Update,
                (
                    move |pending: Populated<
                        (Entity, &PendingAsyncTask<Req>),
                        Without<RunningAsyncTask<Out, Err>>,
                    >,
                          runtime: Res<WorkerRuntime>,
                          wake: Option<Res<JobWake>>,
                          mut commands: Commands| {
                        for (entity, task_spec) in &pending {
                            let request = task_spec.request.clone();
                            let lane = task_spec.lane;
                            let waker = wake.as_deref().map(|wake| wake.0.clone());
                            match WorkerTask::try_from((
                                &runtime.0,
                                lane,
                                waker,
                                move |cancel| run(request, cancel),
                                true,
                            )) {
                                Ok(task) => {
                                    commands
                                        .entity(entity)
                                        .try_remove::<(
                                            PendingAsyncTask<Req>,
                                            AsyncTaskCompleted<Out>,
                                            AsyncTaskFailed<Err>,
                                        )>()
                                        .try_insert(RunningAsyncTask { task, lane });
                                    if let Some(wake) = wake.as_deref() {
                                        wake.0.wake_by_ref();
                                    }
                                }
                                Err(SpawnError::Full) => {}
                                Err(SpawnError::Unavailable) => {
                                    commands
                                        .entity(entity)
                                        .try_remove::<(
                                            PendingAsyncTask<Req>,
                                            AsyncTaskCompleted<Out>,
                                        )>()
                                        .try_insert(AsyncTaskFailed::<Err> {
                                            error: AsyncTaskError::Unavailable,
                                        });
                                    if let Some(wake) = wake.as_deref() {
                                        wake.0.wake_by_ref();
                                    }
                                }
                            }
                        }
                    },
                    ApplyDeferred,
                )
                    .chain()
                    .in_set(AsyncTaskSet::Start),
            )
            .add_systems(
                Update,
                (poll_tasks::<Out, Err>, ApplyDeferred)
                    .chain()
                    .in_set(AsyncTaskSet::Poll),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn wake_on_add<T: Component>(_: On<Add<T>>, If(wake): If<Res<JobWake>>) {
    wake.0.wake_by_ref();
}

fn wake_on_remove<T: Component>(_: On<Remove<T>>, If(wake): If<Res<JobWake>>) {
    wake.0.wake_by_ref();
}

fn poll_tasks<Out, Err>(
    mut running: Populated<(Entity, &mut RunningAsyncTask<Out, Err>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) where
    Out: Send + Sync + 'static,
    Err: Send + Sync + 'static,
{
    for (entity, mut active) in &mut running {
        if !bool::from(&active.task) {
            continue;
        }
        let Some(outcome) = active.task.next() else {
            commands
                .entity(entity)
                .try_remove::<RunningAsyncTask<Out, Err>>();
            continue;
        };
        match outcome {
            Ok(Ok(output)) => {
                commands
                    .entity(entity)
                    .try_remove::<(RunningAsyncTask<Out, Err>, AsyncTaskFailed<Err>)>()
                    .try_insert(AsyncTaskCompleted(output));
            }
            Ok(Err(error)) => {
                commands
                    .entity(entity)
                    .try_remove::<(RunningAsyncTask<Out, Err>, AsyncTaskCompleted<Out>)>()
                    .try_insert(AsyncTaskFailed {
                        error: AsyncTaskError::Failed(error),
                    });
            }
            Err(panic_payload) => {
                commands
                    .entity(entity)
                    .try_remove::<(RunningAsyncTask<Out, Err>, AsyncTaskCompleted<Out>)>()
                    .try_insert(AsyncTaskFailed::<Err> {
                        error: AsyncTaskError::from(panic_payload),
                    });
            }
        }
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}
