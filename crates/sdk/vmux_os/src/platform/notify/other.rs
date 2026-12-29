use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::notify::dispatch::{DeliverNotificationJob, DeliveryOutcome};

pub(crate) struct PlatformNotifyPlugin;

impl Plugin for PlatformNotifyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            submit
                .in_set(JobSet::Submit)
                .run_if(any_with_component::<DeliverNotificationJob>),
        );
    }
}

fn submit(
    pending: Query<
        (Entity, &DeliverNotificationJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DeliveryOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let _ = (
            &job.title,
            &job.body,
            &job.subtitle,
            job.urgency,
            job.silent,
        );
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            |_| {
                DeliveryOutcome(Err(
                    "native desktop notifications are not supported on this platform".to_string(),
                ))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<DeliverNotificationJob>()
                .try_insert(OperationState::Running);
        }
    }
}
