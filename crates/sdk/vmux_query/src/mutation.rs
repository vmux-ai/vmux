use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, OperationBundle};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, Lane};

use crate::{QueryInvalidateTag, QueryRuntimePlugin, QuerySet};

pub trait MutationRun: Send + Sync + 'static {
    type Input: Clone + Send + Sync + 'static;
    type Output: Clone + Send + Sync + 'static;
    type Rollback: Clone + Send + Sync + 'static;
    type Error: Clone + From<String> + Send + Sync + 'static;

    fn run(input: Self::Input) -> Result<Self::Output, Self::Error>;

    fn lane() -> Lane {
        Lane::Short
    }

    fn invalidate_tags(_input: &Self::Input, _output: &Self::Output) -> Vec<String> {
        Vec::new()
    }
}

pub struct MutationJob<M: MutationRun> {
    pub input: M::Input,
    pub lane: Lane,
}

impl<M: MutationRun> Clone for MutationJob<M> {
    fn clone(&self) -> Self {
        Self {
            input: self.input.clone(),
            lane: self.lane,
        }
    }
}

impl<M: MutationRun> Job for MutationJob<M> {
    type Output = Result<M::Output, M::Error>;

    fn run(self) -> Self::Output {
        M::run(self.input)
    }

    fn lane(&self) -> Lane {
        self.lane
    }
}

#[vmux_ecs::phantom_default]
pub struct MutationPlugin<M: MutationRun>(PhantomData<fn() -> M>);

impl<M: MutationRun> Plugin for MutationPlugin<M> {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredMutation<M>>() {
            return;
        }
        app.insert_resource(RegisteredMutation::<M>(PhantomData))
            .add_plugins(JobPlugin::<MutationJob<M>>::default())
            .add_message::<MutationRequest<M>>()
            .add_message::<MutationCompleted<M>>()
            .add_message::<MutationFailed<M>>()
            .add_systems(Update, dispatch::<M>.in_set(QuerySet::Dispatch))
            .add_systems(Update, collect::<M>.in_set(QuerySet::Collect));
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
struct RegisteredMutation<M: MutationRun>(PhantomData<fn() -> M>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationPhase {
    #[default]
    Pending,
    Running,
    Succeeded,
    Failed,
}

#[derive(Component, Debug)]
pub struct MutationRecord<M: MutationRun> {
    pub input: M::Input,
    pub output: Option<M::Output>,
    pub error: Option<M::Error>,
    pub rollback: Option<M::Rollback>,
    pub invalidate_tags: Vec<String>,
    pub job: Entity,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: MutationRun> Clone for MutationRecord<M> {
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
pub struct MutationRequest<M: MutationRun> {
    pub input: M::Input,
    pub rollback: Option<M::Rollback>,
    pub invalidate_tags: Vec<String>,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: MutationRun> Clone for MutationRequest<M> {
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
pub struct MutationCompleted<M: MutationRun> {
    pub entity: Entity,
    pub output: M::Output,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: MutationRun> Clone for MutationCompleted<M> {
    fn clone(&self) -> Self {
        Self {
            entity: self.entity,
            output: self.output.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct MutationFailed<M: MutationRun> {
    pub entity: Entity,
    pub error: M::Error,
    pub rollback: Option<M::Rollback>,
    pub marker: PhantomData<fn() -> M>,
}

impl<M: MutationRun> Clone for MutationFailed<M> {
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
pub struct MutationClient<'w, M: MutationRun> {
    writer: MessageWriter<'w, MutationRequest<M>>,
}

impl<M: MutationRun> MutationClient<'_, M> {
    pub fn trigger(&mut self, input: M::Input) {
        self.writer.write(MutationRequest {
            input,
            rollback: None,
            invalidate_tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn trigger_optimistic(
        &mut self,
        input: M::Input,
        rollback: M::Rollback,
        invalidate_tags: Vec<String>,
    ) {
        self.writer.write(MutationRequest {
            input,
            rollback: Some(rollback),
            invalidate_tags,
            marker: PhantomData,
        });
    }
}

fn dispatch<M: MutationRun>(
    mut requests: MessageReader<MutationRequest<M>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let job = commands
            .spawn((
                OperationBundle::named("vmux_mutation"),
                JobRequest(MutationJob::<M> {
                    input: request.input.clone(),
                    lane: M::lane(),
                }),
            ))
            .id();
        commands.spawn((
            MutationPhase::Running,
            MutationRecord::<M> {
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

#[allow(clippy::too_many_arguments)]
fn collect<M: MutationRun>(
    mut ready: MessageReader<JobReady<MutationJob<M>>>,
    results: Query<&JobResult<MutationJob<M>>>,
    mut records: Query<(Entity, &mut MutationPhase, &mut MutationRecord<M>)>,
    mut completed: MessageWriter<MutationCompleted<M>>,
    mut failed: MessageWriter<MutationFailed<M>>,
    mut invalidations: MessageWriter<QueryInvalidateTag>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut invalidated = false;
    for event in ready.read() {
        let Ok(result) = results.get(event.entity) else {
            continue;
        };
        let mut matched = false;
        for (entity, mut phase, mut record) in &mut records {
            if record.job != event.entity {
                continue;
            }
            matched = true;
            commands.entity(event.entity).try_despawn();
            match &result.0 {
                Ok(Ok(output)) => {
                    record.output = Some(output.clone());
                    *phase = MutationPhase::Succeeded;
                    for tag in record
                        .invalidate_tags
                        .iter()
                        .cloned()
                        .chain(M::invalidate_tags(&record.input, output))
                    {
                        invalidations.write(QueryInvalidateTag { tag });
                        invalidated = true;
                    }
                    completed.write(MutationCompleted {
                        entity,
                        output: output.clone(),
                        marker: PhantomData,
                    });
                }
                Ok(Err(error)) => {
                    record.error = Some(error.clone());
                    *phase = MutationPhase::Failed;
                    failed.write(MutationFailed {
                        entity,
                        error: error.clone(),
                        rollback: record.rollback.clone(),
                        marker: PhantomData,
                    });
                }
                Err(message) => {
                    let error = M::Error::from(message.clone());
                    record.error = Some(error.clone());
                    *phase = MutationPhase::Failed;
                    failed.write(MutationFailed {
                        entity,
                        error,
                        rollback: record.rollback.clone(),
                        marker: PhantomData,
                    });
                }
            }
            break;
        }
        if !matched {
            commands.entity(event.entity).try_despawn();
        }
    }
    if invalidated && let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}
