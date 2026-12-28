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
        if BlockingTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Short, move |_| {
            let statement = match (&job.subtitle, job.silent, job.urgency) {
                (Some(_), true, _) => {
                    "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv)"
                }
                (Some(_), false, NotificationUrgency::Critical) => {
                    "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv) sound name \"Basso\""
                }
                (Some(_), false, NotificationUrgency::Low | NotificationUrgency::Normal) => {
                    "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv) sound name \"default\""
                }
                (None, true, _) => {
                    "display notification (item 1 of argv) with title (item 2 of argv)"
                }
                (None, false, NotificationUrgency::Critical) => {
                    "display notification (item 1 of argv) with title (item 2 of argv) sound name \"Basso\""
                }
                (None, false, NotificationUrgency::Low | NotificationUrgency::Normal) => {
                    "display notification (item 1 of argv) with title (item 2 of argv) sound name \"default\""
                }
            };
            let mut command = Command::new("osascript");
            command
                .arg("-e")
                .arg("on run argv")
                .arg("-e")
                .arg(statement)
                .arg("-e")
                .arg("end run")
                .arg("--")
                .arg(&job.body)
                .arg(&job.title);
            if let Some(subtitle) = &job.subtitle {
                command.arg(subtitle);
            }
            let result = match command.output() {
                Ok(output) if output.status.success() => Ok(()),
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    if stderr.is_empty() {
                        Err(format!("osascript exited with status {}", output.status))
                    } else {
                        Err(format!("osascript failed: {stderr}"))
                    }
                }
                Err(error) => Err(format!("failed to invoke osascript: {error}")),
            };
            DeliveryOutcome(result)
        })).0 {
            commands
                .entity(entity)
                .try_remove::<DeliverNotificationJob>()
                .try_insert(OperationState::Running);
        }
    }
}
