use std::process::Command;
use std::time::Duration;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::{
    App, Commands, Component, Entity, IntoScheduleConfigs, Plugin, Query, Update, With, Without,
};
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

pub(super) struct ContainersJobsPlugin;

impl Plugin for ContainersJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<DockerListOutcome>::default(),
            BlockingTaskPlugin::<DockerLogsOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_docker_list, submit_docker_logs).in_set(JobSet::Submit),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component, Clone, Copy)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct PendingDockerList;

#[derive(Component)]
pub(super) struct DockerListOutcome(
    pub(super) Result<Vec<(String, String, String, String)>, String>,
);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct PendingDockerLogs {
    pub(super) container_id: String,
}

#[derive(Component)]
pub(super) struct DockerLogsOutcome(pub(super) String);

type PendingDockerListTasks<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static OperationState),
    (
        With<Operation>,
        With<PendingDockerList>,
        Without<BlockingTaskRunning<DockerListOutcome>>,
    ),
>;

type PendingDockerLogTasks<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingDockerLogs, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<DockerLogsOutcome>>,
    ),
>;

fn submit_docker_list(
    pending: PendingDockerListTasks,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if submit.spawn(entity, Lane::Process, || {
            let result = (|| -> Result<Vec<(String, String, String, String)>, String> {
                let mut command = Command::new("docker");
                command.args([
                    "ps",
                    "-a",
                    "--format",
                    "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}",
                ]);
                let output = vmux_job::process::BoundedProcess::run_output(
                    command,
                    Duration::from_secs(5),
                    512 * 1024,
                )
                .map_err(|error| format!("docker unavailable: {error}"))?;
                if !output.status.success() {
                    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    return Err(if err.is_empty() {
                        "docker daemon not running".to_string()
                    } else {
                        err
                    });
                }
                let mut rows = Vec::new();
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    let parts: Vec<&str> = line.split('\t').collect();
                    if parts.len() >= 4 {
                        rows.push((
                            parts[0].to_string(),
                            parts[1].to_string(),
                            parts[2].to_string(),
                            parts[3].to_string(),
                        ));
                    }
                }
                Ok(rows)
            })();
            DockerListOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingDockerList>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_docker_logs(
    pending: PendingDockerLogTasks,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let container_id = request.container_id.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let mut command = Command::new("docker");
            command.args(["logs", "--tail", "80", &container_id]);
            let text = match vmux_job::process::BoundedProcess::run_output(
                command,
                Duration::from_secs(5),
                512 * 1024,
            ) {
                Ok(out) => {
                    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if !stderr.trim().is_empty() {
                        if !combined.is_empty() {
                            combined.push('\n');
                        }
                        combined.push_str(&stderr);
                    }
                    combined
                }
                Err(error) => format!("failed to read logs: {error}"),
            };
            DockerLogsOutcome(text)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingDockerLogs>()
                .try_insert(OperationState::Running);
        }
    }
}
