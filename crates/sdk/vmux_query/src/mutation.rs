use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, Operation, OperationBundle, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};

use crate::{QueryInvalidateTag, QueryRuntimePlugin, QuerySet};

pub struct MutationPlugin<
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static = (),
    E: Clone + From<String> + Send + Sync + 'static = String,
> {
    run: fn(I) -> Result<O, E>,
    lane: Lane,
    invalidate_tags: Option<fn(&I, &O) -> Vec<String>>,
    marker: PhantomData<fn() -> (M, R)>,
}

impl<M, I, O, R, E> MutationPlugin<M, I, O, R, E>
where
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    pub fn new(run: fn(I) -> Result<O, E>) -> Self {
        Self {
            run,
            lane: Lane::Short,
            invalidate_tags: None,
            marker: PhantomData,
        }
    }

    pub fn with_lane(mut self, lane: Lane) -> Self {
        self.lane = lane;
        self
    }

    pub fn with_invalidate_tags(mut self, invalidate_tags: fn(&I, &O) -> Vec<String>) -> Self {
        self.invalidate_tags = Some(invalidate_tags);
        self
    }
}

impl<M, I, O, R, E> Plugin for MutationPlugin<M, I, O, R, E>
where
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<MutationDefaults<M>>() {
            return;
        }
        let run = self.run;
        app.insert_resource(MutationDefaults::<M> {
            lane: self.lane,
            marker: PhantomData,
        })
        .add_plugins(BlockingTaskPlugin::<MutationTaskOutcome<M, O, E>>::default())
        .add_message::<MutationRequest<M, I, R>>()
        .add_message::<MutationCompleted<M, O>>()
        .add_message::<MutationFailed<M, R, E>>()
        .add_systems(Update, dispatch::<M, I, O, R, E>.in_set(QuerySet::Dispatch))
        .add_systems(
            Update,
            (move |pending: PendingMutationTasks<M, I, O, E>,
                   mut submit: BlockingSubmit,
                   mut commands: Commands| {
                for (entity, request, state) in &pending {
                    if !matches!(state, OperationState::Pending | OperationState::Running) {
                        continue;
                    }
                    let input = request.input.clone();
                    if submit.spawn(
                        entity,
                        request.lane,
                        move || MutationTaskOutcome::<M, O, E> {
                            result: run(input),
                            marker: PhantomData,
                        },
                    ) {
                        commands
                            .entity(entity)
                            .try_remove::<PendingMutationRun<M, I>>()
                            .try_insert(OperationState::Running);
                    }
                }
            })
            .in_set(JobSet::Submit),
        )
        .add_systems(Update, collect::<M, I, O, R, E>.in_set(QuerySet::Collect));
        if let Some(extract_tags) = self.invalidate_tags {
            app.add_systems(
                Update,
                (move |mut completed: MessageReader<MutationCompleted<M, O>>,
                       records: Query<&MutationRecord<M, I, O, R, E>>,
                       mut invalidations: MessageWriter<QueryInvalidateTag>,
                       wake: Option<Res<JobWake>>| {
                    let mut invalidated = false;
                    for event in completed.read() {
                        let Ok(record) = records.get(event.entity) else {
                            continue;
                        };
                        for tag in extract_tags(&record.input, &event.output) {
                            invalidations.write(QueryInvalidateTag { tag });
                            invalidated = true;
                        }
                    }
                    if invalidated && let Some(wake) = wake {
                        wake.0.wake_by_ref();
                    }
                })
                .after(collect::<M, I, O, R, E>)
                .in_set(QuerySet::Collect),
            );
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<QueryRuntimePlugin>(),
            "MutationPlugin requires QueryRuntimePlugin"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct MutationDefaults<M: Send + Sync + 'static> {
    lane: Lane,
    marker: PhantomData<fn() -> M>,
}

#[derive(Component)]
struct PendingMutationRun<M: Send + Sync + 'static, I: Clone + Send + Sync + 'static> {
    input: I,
    lane: Lane,
    marker: PhantomData<fn() -> M>,
}

#[derive(Component)]
struct MutationTaskOutcome<
    M: Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> {
    result: Result<O, E>,
    marker: PhantomData<fn() -> M>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationPhase {
    #[default]
    Pending,
    Running,
    Succeeded,
    Failed,
}

#[derive(Component, Debug)]
pub struct MutationRecord<
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static = (),
    E: Clone + Send + Sync + 'static = String,
> {
    pub input: I,
    pub output: Option<O>,
    pub error: Option<E>,
    pub rollback: Option<R>,
    pub invalidate_tags: Vec<String>,
    pub job: Entity,
    pub marker: PhantomData<fn() -> M>,
}

impl<
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> Clone for MutationRecord<M, I, O, R, E>
{
    fn clone(&self) -> Self {
        Self {
            input: self.input.clone(),
            output: self.output.clone(),
            error: self.error.clone(),
            rollback: self.rollback.clone(),
            invalidate_tags: self.invalidate_tags.clone(),
            job: self.job,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct MutationRequest<
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static = (),
> {
    pub input: I,
    pub rollback: Option<R>,
    pub invalidate_tags: Vec<String>,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: Send + Sync + 'static, I: Clone + Send + Sync + 'static, R: Clone + Send + Sync + 'static>
    Clone for MutationRequest<M, I, R>
{
    fn clone(&self) -> Self {
        Self {
            input: self.input.clone(),
            rollback: self.rollback.clone(),
            invalidate_tags: self.invalidate_tags.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct MutationCompleted<M: Send + Sync + 'static, O: Clone + Send + Sync + 'static> {
    pub entity: Entity,
    pub output: O,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: Send + Sync + 'static, O: Clone + Send + Sync + 'static> Clone for MutationCompleted<M, O> {
    fn clone(&self) -> Self {
        Self {
            entity: self.entity,
            output: self.output.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct MutationFailed<
    M: Send + Sync + 'static,
    R: Clone + Send + Sync + 'static = (),
    E: Clone + Send + Sync + 'static = String,
> {
    pub entity: Entity,
    pub error: E,
    pub rollback: Option<R>,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: Send + Sync + 'static, R: Clone + Send + Sync + 'static, E: Clone + Send + Sync + 'static>
    Clone for MutationFailed<M, R, E>
{
    fn clone(&self) -> Self {
        Self {
            entity: self.entity,
            error: self.error.clone(),
            rollback: self.rollback.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(SystemParam)]
pub struct MutationClient<
    'w,
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static = (),
> {
    writer: MessageWriter<'w, MutationRequest<M, I, R>>,
}

impl<M, I, R> MutationClient<'_, M, I, R>
where
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    pub fn trigger(&mut self, input: I) {
        self.writer.write(MutationRequest {
            input,
            rollback: None,
            invalidate_tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn trigger_optimistic(&mut self, input: I, rollback: R, invalidate_tags: Vec<String>) {
        self.writer.write(MutationRequest {
            input,
            rollback: Some(rollback),
            invalidate_tags,
            marker: PhantomData,
        });
    }
}

#[derive(SystemParam)]
struct MutationOutcomeWriters<
    'w,
    M: Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> {
    completed: MessageWriter<'w, MutationCompleted<M, O>>,
    failed: MessageWriter<'w, MutationFailed<M, R, E>>,
    invalidations: MessageWriter<'w, QueryInvalidateTag>,
}

type PendingMutationTasks<'w, 's, M, I, O, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingMutationRun<M, I>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<MutationTaskOutcome<M, O, E>>>,
    ),
>;

type CompletedMutationTasks<'w, 's, M, O, E> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static MutationTaskOutcome<M, O, E>>,
        Option<&'static BlockingTaskFailed<MutationTaskOutcome<M, O, E>>>,
    ),
    (
        With<Operation>,
        Or<(
            With<MutationTaskOutcome<M, O, E>>,
            With<BlockingTaskFailed<MutationTaskOutcome<M, O, E>>>,
        )>,
    ),
>;

type MutationRecords<'w, 's, M, I, O, R, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut MutationPhase,
        &'static mut MutationRecord<M, I, O, R, E>,
    ),
>;

fn dispatch<M, I, O, R, E>(
    mut requests: MessageReader<MutationRequest<M, I, R>>,
    defaults: Res<MutationDefaults<M>>,
    mut commands: Commands,
) where
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    for request in requests.read() {
        let job = commands
            .spawn((
                OperationBundle::named("vmux_mutation"),
                PendingMutationRun::<M, I> {
                    input: request.input.clone(),
                    lane: defaults.lane,
                    marker: PhantomData,
                },
            ))
            .id();
        commands.spawn((
            MutationPhase::Running,
            MutationRecord::<M, I, O, R, E> {
                input: request.input.clone(),
                output: None,
                error: None,
                rollback: request.rollback.clone(),
                invalidate_tags: request.invalidate_tags.clone(),
                job,
                marker: PhantomData,
            },
        ));
    }
}

fn collect<M, I, O, R, E>(
    completed: CompletedMutationTasks<M, O, E>,
    mut records: MutationRecords<M, I, O, R, E>,
    mut writers: MutationOutcomeWriters<M, O, R, E>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) where
    M: Send + Sync + 'static,
    I: Clone + Send + Sync + 'static,
    O: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    let mut invalidated = false;
    for (job_entity, outcome, failed) in &completed {
        let mut matched = false;
        for (entity, mut phase, mut record) in &mut records {
            if record.job != job_entity {
                continue;
            }
            matched = true;
            commands.entity(job_entity).try_despawn();
            let failure = if let Some(outcome) = outcome {
                match &outcome.result {
                    Ok(output) => {
                        record.output = Some(output.clone());
                        *phase = MutationPhase::Succeeded;
                        for tag in record.invalidate_tags.iter().cloned() {
                            writers.invalidations.write(QueryInvalidateTag { tag });
                            invalidated = true;
                        }
                        writers.completed.write(MutationCompleted {
                            entity,
                            output: output.clone(),
                            marker: PhantomData,
                        });
                        None
                    }
                    Err(error) => Some(error.clone()),
                }
            } else {
                failed.map(|failed| E::from(failed.error.to_string()))
            };
            if let Some(error) = failure {
                record.error = Some(error.clone());
                *phase = MutationPhase::Failed;
                writers.failed.write(MutationFailed {
                    entity,
                    error,
                    rollback: record.rollback.clone(),
                    marker: PhantomData,
                });
            }
            break;
        }
        if !matched {
            commands.entity(job_entity).try_despawn();
        }
    }
    if invalidated && let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}
