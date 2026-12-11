use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use tokio::task::JoinHandle;
use vmux_api::protocol::{AgentAttachment, ApprovalDecision};
use vmux_api::session::{
    ApprovalRequest, ClientOpId, ModelOptionEntry, PromptRequest, RemoteMediaEntry,
    RemoteModelState, SessionId,
};
use vmux_api::team::TeamMemberRow;
use vmux_ecs::{JobWake, TokioRuntime};

use super::{ConnectionHandle, StreamHandle};
use crate::client::{CollectSet, SubmitSet};
use crate::driver::remote::ApiError;

pub(super) struct IoCommandsPlugin;

impl BevyPlugin for IoCommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                collect_send_prompt,
                collect_cancel_chat,
                collect_approve_call,
                collect_select_model,
                collect_set_effort,
                collect_read_models,
                collect_read_media,
                collect_read_team,
            )
                .in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (
                submit_send_prompt,
                submit_cancel_chat,
                submit_approve_call,
                submit_select_model,
                submit_set_effort,
                submit_read_models,
                submit_read_media,
                submit_read_team,
            )
                .in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct SendPromptJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) client_op_id: ClientOpId,
    pub(crate) text: String,
    pub(crate) attachments: Vec<AgentAttachment>,
}

#[derive(Component)]
pub(crate) struct SendPromptReceipt(pub(crate) Result<(), ApiError>);

#[derive(Component)]
struct SendPromptTask(JoinHandle<Result<(), ApiError>>);

#[derive(Component)]
pub(crate) struct CancelChatJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
}

#[derive(Component)]
pub(crate) struct CancelChatReceipt(pub(crate) Result<(), ApiError>);

#[derive(Component)]
struct CancelChatTask(JoinHandle<Result<(), ApiError>>);

#[derive(Component)]
pub(crate) struct ApproveCallJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) call_id: String,
    pub(crate) decision: ApprovalDecision,
}

#[derive(Component)]
pub(crate) struct ApproveCallReceipt(pub(crate) Result<(), ApiError>);

#[derive(Component)]
struct ApproveCallTask(JoinHandle<Result<(), ApiError>>);

#[derive(Component)]
pub(crate) struct SelectRemoteModelJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) model_id: String,
}

#[derive(Component)]
pub(crate) struct SelectRemoteModelReceipt(pub(crate) Result<(), ApiError>);

#[derive(Component)]
struct SelectRemoteModelTask(JoinHandle<Result<(), ApiError>>);

#[derive(Component)]
pub(crate) struct SetRemoteEffortJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) level: String,
}

#[derive(Component)]
pub(crate) struct SetRemoteEffortReceipt(pub(crate) Result<(), ApiError>);

#[derive(Component)]
struct SetRemoteEffortTask(JoinHandle<Result<(), ApiError>>);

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

fn submit_send_prompt(
    jobs: Query<(Entity, &SendPromptJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let request = PromptRequest {
            client_op_id: job.client_op_id.clone(),
            text: job.text.clone(),
            attachments: job.attachments.clone(),
        };
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.send_prompt(&sid, &request).await
        });
        commands
            .entity(entity)
            .remove::<SendPromptJob>()
            .insert(SendPromptTask(task));
    }
}

fn collect_send_prompt(mut tasks: Query<(Entity, &mut SendPromptTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<SendPromptTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<SendPromptTask>()
            .insert(SendPromptReceipt(result));
    }
}

fn submit_cancel_chat(
    jobs: Query<(Entity, &CancelChatJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.cancel(&sid).await
        });
        commands
            .entity(entity)
            .remove::<CancelChatJob>()
            .insert(CancelChatTask(task));
    }
}

fn collect_cancel_chat(mut tasks: Query<(Entity, &mut CancelChatTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<CancelChatTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<CancelChatTask>()
            .insert(CancelChatReceipt(result));
    }
}

fn submit_approve_call(
    jobs: Query<(Entity, &ApproveCallJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let request = ApprovalRequest {
            call_id: job.call_id.clone(),
            decision: job.decision,
        };
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.approve(&sid, &request).await
        });
        commands
            .entity(entity)
            .remove::<ApproveCallJob>()
            .insert(ApproveCallTask(task));
    }
}

fn collect_approve_call(mut tasks: Query<(Entity, &mut ApproveCallTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ApproveCallTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ApproveCallTask>()
            .insert(ApproveCallReceipt(result));
    }
}

fn submit_select_model(
    jobs: Query<(Entity, &SelectRemoteModelJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let model_id = job.model_id.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.select_model(&sid, &model_id).await
        });
        commands
            .entity(entity)
            .remove::<SelectRemoteModelJob>()
            .insert(SelectRemoteModelTask(task));
    }
}

fn collect_select_model(
    mut tasks: Query<(Entity, &mut SelectRemoteModelTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<SelectRemoteModelTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<SelectRemoteModelTask>()
            .insert(SelectRemoteModelReceipt(result));
    }
}

fn submit_set_effort(
    jobs: Query<(Entity, &SetRemoteEffortJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let level = job.level.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.set_effort(&sid, &level).await
        });
        commands
            .entity(entity)
            .remove::<SetRemoteEffortJob>()
            .insert(SetRemoteEffortTask(task));
    }
}

fn collect_set_effort(
    mut tasks: Query<(Entity, &mut SetRemoteEffortTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<SetRemoteEffortTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<SetRemoteEffortTask>()
            .insert(SetRemoteEffortReceipt(result));
    }
}

fn submit_read_models(
    jobs: Query<(Entity, &ReadModelsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let result = match handle.require_api() {
                Ok(api) => api.models(&sid).await,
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

fn collect_read_models(mut tasks: Query<(Entity, &mut ReadModelsTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let receipt = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadModelsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadModelsTask>()
            .insert(receipt);
    }
}

fn submit_read_media(
    jobs: Query<(Entity, &ReadMediaJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let query = job.query.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.media(&sid, &query).await
        });
        commands
            .entity(entity)
            .remove::<ReadMediaJob>()
            .insert(ReadMediaTask(task));
    }
}

fn collect_read_media(mut tasks: Query<(Entity, &mut ReadMediaTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadMediaTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadMediaTask>()
            .insert(ReadMediaReceipt(result));
    }
}

fn submit_read_team(
    jobs: Query<(Entity, &ReadTeamJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.team().await
        });
        commands
            .entity(entity)
            .remove::<ReadTeamJob>()
            .insert(ReadTeamTask(task));
    }
}

fn collect_read_team(mut tasks: Query<(Entity, &mut ReadTeamTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadTeamTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadTeamTask>()
            .insert(ReadTeamReceipt(result));
    }
}
