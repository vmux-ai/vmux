use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Populated, Res};
use vmux_api::protocol::{
    AgentAttachment, AgentSelectModel, AgentSetEffort, ApprovalDecision, SharedMessage,
};
use vmux_api::session::SessionId;
use vmux_ecs::{AsyncRuntime, JobWake, OperationRetained, OperationState};

use super::rpc::{ApiError, QuicRpc, RpcApplyFn};
use super::{ConnectionHandle, PendingIoTask};
use crate::client::{CollectSet, SubmitSet};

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
            )
                .in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct SendPromptJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) text: String,
    pub(crate) attachments: Vec<AgentAttachment>,
}

#[derive(Component)]
pub(crate) struct SendPromptReceipt(pub(crate) Result<(), ApiError>);

type SendPromptTask = PendingIoTask<SendPromptJob, Result<(), ApiError>>;

#[derive(Component)]
pub(crate) struct CancelChatJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
}

#[derive(Component)]
pub(crate) struct CancelChatReceipt(pub(crate) Result<(), ApiError>);

type CancelChatTask = PendingIoTask<CancelChatJob, Result<(), ApiError>>;

#[derive(Component)]
pub(crate) struct ApproveCallJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) call_id: String,
    pub(crate) decision: ApprovalDecision,
}

#[derive(Component)]
pub(crate) struct ApproveCallReceipt(pub(crate) Result<(), ApiError>);

type ApproveCallTask = PendingIoTask<ApproveCallJob, Result<(), ApiError>>;

#[derive(Component)]
pub(crate) struct SelectRemoteModelJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) model_id: String,
}

#[derive(Component)]
pub(crate) struct SelectRemoteModelReceipt(pub(crate) Result<(), ApiError>);

type SelectRemoteModelTask = PendingIoTask<SelectRemoteModelJob, Result<(), ApiError>>;

#[derive(Component)]
pub(crate) struct SetRemoteEffortJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
    pub(crate) level: String,
}

#[derive(Component)]
pub(crate) struct SetRemoteEffortReceipt(pub(crate) Result<(), ApiError>);

type SetRemoteEffortTask = PendingIoTask<SetRemoteEffortJob, Result<(), ApiError>>;

fn submit_send_prompt(
    jobs: Populated<(Entity, &SendPromptJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentInput {
            sid: job.sid.0.clone(),
            text: job.text.clone(),
            context: None,
            attachments: job.attachments.clone(),
            preferred_mode: None,
        };
        let task = SendPromptTask::from((&*runtime, wake.as_deref(), async move {
            RpcApplyFn::from(QuicRpc::try_from(&handle)?)(message).await
        }));
        commands
            .entity(entity)
            .remove::<SendPromptJob>()
            .insert(task);
    }
}

fn collect_send_prompt(
    mut tasks: Populated<(Entity, &mut SendPromptTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<SendPromptTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<SendPromptTask>()
            .insert(SendPromptReceipt(result));
    }
}

fn submit_cancel_chat(
    jobs: Populated<(Entity, &CancelChatJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentCancel {
            sid: job.sid.0.clone(),
        };
        let task = CancelChatTask::from((&*runtime, wake.as_deref(), async move {
            RpcApplyFn::from(QuicRpc::try_from(&handle)?)(message).await
        }));
        commands
            .entity(entity)
            .remove::<CancelChatJob>()
            .insert(task);
    }
}

fn collect_cancel_chat(
    mut tasks: Populated<(Entity, &mut CancelChatTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<CancelChatTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<CancelChatTask>()
            .insert(CancelChatReceipt(result));
    }
}

fn submit_approve_call(
    jobs: Populated<(Entity, &ApproveCallJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentApprove {
            sid: job.sid.0.clone(),
            call_id: job.call_id.clone(),
            decision: job.decision,
        };
        let task = ApproveCallTask::from((&*runtime, wake.as_deref(), async move {
            RpcApplyFn::from(QuicRpc::try_from(&handle)?)(message).await
        }));
        commands
            .entity(entity)
            .remove::<ApproveCallJob>()
            .insert(task);
    }
}

fn collect_approve_call(
    mut tasks: Populated<(Entity, &mut ApproveCallTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<ApproveCallTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<ApproveCallTask>()
            .insert(ApproveCallReceipt(result));
    }
}

fn submit_select_model(
    jobs: Populated<(Entity, &SelectRemoteModelJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentSelectModel {
            request: AgentSelectModel {
                sid: job.sid.0.clone(),
                model_id: job.model_id.clone(),
            },
        };
        let task = SelectRemoteModelTask::from((&*runtime, wake.as_deref(), async move {
            RpcApplyFn::from(QuicRpc::try_from(&handle)?)(message).await
        }));
        commands
            .entity(entity)
            .remove::<SelectRemoteModelJob>()
            .insert(task);
    }
}

fn collect_select_model(
    mut tasks: Populated<(Entity, &mut SelectRemoteModelTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<SelectRemoteModelTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<SelectRemoteModelTask>()
            .insert(SelectRemoteModelReceipt(result));
    }
}

fn submit_set_effort(
    jobs: Populated<(Entity, &SetRemoteEffortJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let message = SharedMessage::AgentSetEffort {
            request: AgentSetEffort {
                sid: job.sid.0.clone(),
                level: job.level.clone(),
            },
        };
        let task = SetRemoteEffortTask::from((&*runtime, wake.as_deref(), async move {
            RpcApplyFn::from(QuicRpc::try_from(&handle)?)(message).await
        }));
        commands
            .entity(entity)
            .remove::<SetRemoteEffortJob>()
            .insert(task);
    }
}

fn collect_set_effort(
    mut tasks: Populated<(Entity, &mut SetRemoteEffortTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<SetRemoteEffortTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<SetRemoteEffortTask>()
            .insert(SetRemoteEffortReceipt(result));
    }
}
