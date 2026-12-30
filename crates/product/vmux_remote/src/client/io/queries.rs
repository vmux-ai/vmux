use std::task::Poll;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Populated, Res};
use tokio::task::JoinHandle;
use vmux_api::protocol::{AgentListModels, SharedMessage};
use vmux_api::session::{ModelOptionEntry, RemoteMediaEntry, RemoteModelState, SessionId};
use vmux_api::team::TeamMemberRow;
use vmux_ecs::{JobWake, OperationRetained, OperationState, TokioRuntime};

use super::rpc::{ApiError, RpcBrokerJsonFn, RpcMediaFn};
use super::{ConnectionHandle, StreamHandle};
use crate::client::{CollectSet, SubmitSet};

pub(super) struct IoQueriesPlugin;

impl BevyPlugin for IoQueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (collect_read_models, collect_read_media, collect_read_team).in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (submit_read_models, submit_read_media, submit_read_team).in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct ReadModelsJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
}

#[derive(Component)]
pub(crate) struct ReadModelsReceipt {
    pub(crate) models: Vec<ModelOptionEntry>,
    pub(crate) selected_id: String,
    pub(crate) effort_levels: Vec<String>,
    pub(crate) effort: String,
    pub(crate) error: Option<ApiError>,
}

impl From<Result<RemoteModelState, ApiError>> for ReadModelsReceipt {
    fn from(result: Result<RemoteModelState, ApiError>) -> Self {
        match result {
            Ok(state) => Self {
                models: state.models,
                selected_id: state.selected_id,
                effort_levels: state.effort_levels,
                effort: state.effort,
                error: None,
            },
            Err(error) => Self {
                models: Vec::new(),
                selected_id: String::new(),
                effort_levels: Vec::new(),
                effort: String::new(),
                error: Some(error),
            },
        }
    }
}

impl From<&ReadModelsReceipt> for RemoteModelState {
    fn from(receipt: &ReadModelsReceipt) -> Self {
        Self {
            models: receipt.models.clone(),
            selected_id: receipt.selected_id.clone(),
            effort_levels: receipt.effort_levels.clone(),
            effort: receipt.effort.clone(),
        }
    }
}

#[derive(Component)]
struct ReadModelsTask(JoinHandle<ReadModelsReceipt>);

#[derive(Component)]
pub(crate) struct ReadMediaJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) query: String,
}

#[derive(Component)]
pub(crate) struct ReadMediaReceipt(pub(crate) Result<Vec<RemoteMediaEntry>, ApiError>);

#[derive(Component)]
struct ReadMediaTask(JoinHandle<Result<Vec<RemoteMediaEntry>, ApiError>>);

#[derive(Component)]
pub(crate) struct ReadTeamJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ReadTeamReceipt(pub(crate) Result<Vec<TeamMemberRow>, ApiError>);

#[derive(Component)]
struct ReadTeamTask(JoinHandle<Result<Vec<TeamMemberRow>, ApiError>>);

fn submit_read_models(
    jobs: Populated<(Entity, &ReadModelsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentListModels {
            request: AgentListModels {
                sid: job.sid.0.clone(),
            },
        };
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let result = match handle.require_rpc() {
                Ok(rpc) => match RpcBrokerJsonFn::from(rpc)(message).await {
                    Ok(json) => serde_json::from_str(&json)
                        .map_err(|error| ApiError::Message(error.to_string())),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            ReadModelsReceipt::from(result)
        });
        commands
            .entity(entity)
            .remove::<ReadModelsJob>()
            .insert(ReadModelsTask(task));
    }
}

fn collect_read_models(
    mut tasks: Populated<(Entity, &mut ReadModelsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let receipt = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadModelsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadModelsTask>()
            .insert(receipt);
    }
}

fn submit_read_media(
    jobs: Populated<(Entity, &ReadMediaJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let query = job.query.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            RpcMediaFn::from(handle.require_rpc()?)(sid, query).await
        });
        commands
            .entity(entity)
            .remove::<ReadMediaJob>()
            .insert(ReadMediaTask(task));
    }
}

fn collect_read_media(mut tasks: Populated<(Entity, &mut ReadMediaTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadMediaTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadMediaTask>()
            .insert(ReadMediaReceipt(result));
    }
}

fn submit_read_team(
    jobs: Populated<(Entity, &ReadTeamJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let json =
                RpcBrokerJsonFn::from(handle.require_rpc()?)(SharedMessage::AgentListTeam).await?;
            serde_json::from_str(&json).map_err(|error| ApiError::Message(error.to_string()))
        });
        commands
            .entity(entity)
            .remove::<ReadTeamJob>()
            .insert(ReadTeamTask(task));
    }
}

fn collect_read_team(mut tasks: Populated<(Entity, &mut ReadTeamTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadTeamTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadTeamTask>()
            .insert(ReadTeamReceipt(result));
    }
}
