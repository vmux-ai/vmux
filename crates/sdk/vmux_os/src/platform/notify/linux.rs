use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::notify::dispatch::{DeliverNotificationJob, DeliveryOutcome};
use crate::notify::model::NotificationUrgency;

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
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let urgency = match job.urgency {
                    NotificationUrgency::Low => "low",
                    NotificationUrgency::Normal => "normal",
                    NotificationUrgency::Critical => "critical",
                };
                let body = match &job.subtitle {
                    Some(subtitle) => format!("{subtitle}\n{}", job.body),
                    None => job.body.clone(),
                };
                let mut command = Command::new("notify-send");
                command.arg("--urgency").arg(urgency);
                if job.silent {
                    command.arg("--hint").arg("int:suppress-sound:1");
                }
                command.arg("--").arg(&job.title).arg(&body);
                let result = match command.output() {
                    Ok(output) if output.status.success() => Ok(()),
                    Ok(output) => {
                        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                        if stderr.is_empty() {
                            Err(format!("notify-send exited with status {}", output.status))
                        } else {
                            Err(format!("notify-send failed: {stderr}"))
                        }
                    }
                    Err(error) => Err(format!("failed to invoke notify-send: {error}")),
                };
                DeliveryOutcome(result)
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
