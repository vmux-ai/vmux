use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use vmux_api::session::{RemoteEvent, RemoteStatus, SessionId};
use vmux_ecs::time::{Clock, Deadline, DeadlineOps, DeadlinePlugin};
use vmux_ecs::{Operation, OperationRetained, OperationState};
use vmux_session::host::{Models, Reported};

use super::{
    ModelPollState, ModelsReadOp, MountInterest, MountInterestKind, PromptSendOp, ScopedActionOp,
};
use crate::client::catalog::RemoteSessionItem;
use crate::client::connection::{
    ActiveConnectionHandle, ConnectionSource, MobileRoot, SourceEpoch, SourceUnauthorized,
};
use crate::client::io::{
    ApproveCallReceipt, CancelChatReceipt, ReadModelsJob, ReadModelsReceipt,
    SelectRemoteModelReceipt, SendPromptReceipt, SetRemoteEffortReceipt,
};
use crate::client::session::{SelectedSession, SessionGeneration};
use crate::client::{DecideSet, MaterializeAdoptSet};
use crate::driver::remote::ApiError;

pub(super) struct ModelPoll;

pub(super) struct ActionsReceiptsPlugin;

impl BevyPlugin for ActionsReceiptsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<ModelPoll>::default())
            .add_systems(
                PreUpdate,
                (adopt_prompt_send, adopt_simple, adopt_models).in_set(MaterializeAdoptSet),
            )
            .add_systems(PreUpdate, poll_models.in_set(DecideSet));
    }
}

fn adopt_prompt_send(
    ops: Query<(Entity, &PromptSendOp, &SendPromptReceipt)>,
    roots: Query<&SessionGeneration, With<MobileRoot>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    mut reported: MessageWriter<Reported>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    let current_epoch = sources.single().map(|epoch| epoch.0).ok();
    let current_generation = roots.single().map(|generation| generation.0).ok();
    for (entity, op, receipt) in &ops {
        commands
            .entity(entity)
            .remove::<SendPromptReceipt>()
            .remove::<PromptSendOp>()
            .remove::<OperationRetained>();
        let valid_source = current_epoch == Some(op.source_epoch);
        let valid = valid_source && current_generation == Some(op.session_generation);
        match &receipt.0 {
            Err(ApiError::Unauthorized) if valid_source => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.source_epoch,
                });
            }
            Err(ApiError::Message(message)) if valid => {
                reported.write(Reported(RemoteEvent::Status {
                    status: RemoteStatus::Errored(message.clone()),
                }));
            }
            Err(ApiError::NotFound) if valid => {
                reported.write(Reported(RemoteEvent::Status {
                    status: RemoteStatus::Errored(ApiError::NotFound.to_string()),
                }));
            }
            _ => {}
        }
        let state = if receipt.0.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        commands.entity(entity).insert(state);
    }
}

fn adopt_simple(
    cancels: Query<(Entity, &ScopedActionOp, &CancelChatReceipt)>,
    approves: Query<(Entity, &ScopedActionOp, &ApproveCallReceipt)>,
    models: Query<(Entity, &ScopedActionOp, &SelectRemoteModelReceipt)>,
    efforts: Query<(Entity, &ScopedActionOp, &SetRemoteEffortReceipt)>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    let current_epoch = sources.single().map(|epoch| epoch.0).ok();
    for (entity, op, receipt) in &cancels {
        if let Err(ApiError::Unauthorized) = &receipt.0
            && current_epoch == Some(op.source_epoch)
        {
            unauthorized.write(SourceUnauthorized {
                source: op.source,
                epoch: op.source_epoch,
            });
        } else if let Err(error) = &receipt.0 {
            tracing::warn!("cancelling failed: {error:?}");
        }
        commands
            .entity(entity)
            .remove::<CancelChatReceipt>()
            .remove::<ScopedActionOp>()
            .remove::<OperationRetained>()
            .insert(if receipt.0.is_ok() {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            });
    }
    for (entity, op, receipt) in &approves {
        if let Err(ApiError::Unauthorized) = &receipt.0
            && current_epoch == Some(op.source_epoch)
        {
            unauthorized.write(SourceUnauthorized {
                source: op.source,
                epoch: op.source_epoch,
            });
        } else if let Err(error) = &receipt.0 {
            tracing::warn!("approving failed: {error:?}");
        }
        commands
            .entity(entity)
            .remove::<ApproveCallReceipt>()
            .remove::<ScopedActionOp>()
            .remove::<OperationRetained>()
            .insert(if receipt.0.is_ok() {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            });
    }
    for (entity, op, receipt) in &models {
        if let Err(ApiError::Unauthorized) = &receipt.0
            && current_epoch == Some(op.source_epoch)
        {
            unauthorized.write(SourceUnauthorized {
                source: op.source,
                epoch: op.source_epoch,
            });
        } else if let Err(error) = &receipt.0 {
            tracing::warn!("selecting the model failed: {error:?}");
        }
        commands
            .entity(entity)
            .remove::<SelectRemoteModelReceipt>()
            .remove::<ScopedActionOp>()
            .remove::<OperationRetained>()
            .insert(if receipt.0.is_ok() {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            });
    }
    for (entity, op, receipt) in &efforts {
        if let Err(ApiError::Unauthorized) = &receipt.0
            && current_epoch == Some(op.source_epoch)
        {
            unauthorized.write(SourceUnauthorized {
                source: op.source,
                epoch: op.source_epoch,
            });
        } else if let Err(error) = &receipt.0 {
            tracing::warn!("setting the effort failed: {error:?}");
        }
        commands
            .entity(entity)
            .remove::<SetRemoteEffortReceipt>()
            .remove::<ScopedActionOp>()
            .remove::<OperationRetained>()
            .insert(if receipt.0.is_ok() {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            });
    }
}

#[allow(clippy::type_complexity)]
fn poll_models(
    mut roots: Query<
        (
            &SessionGeneration,
            Option<&SelectedSession>,
            &mut ModelPollState,
            Option<&Deadline<ModelPoll>>,
        ),
        With<MobileRoot>,
    >,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    interests: Query<&MountInterest>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let has_chat_interest = interests
        .iter()
        .any(|interest| interest.kind == MountInterestKind::Chat);
    if !has_chat_interest {
        return;
    }
    let Ok((generation, selected, mut poll, deadline)) = roots.single_mut() else {
        return;
    };
    let Some(selected) = selected else {
        return;
    };
    let Ok(session_id) = sessions.get(selected.0) else {
        return;
    };
    if poll.completed || poll.in_flight || poll.attempts_remaining == 0 {
        return;
    }
    if deadline.is_some_and(|deadline| !DeadlineOps(deadline).is_due(&clock)) {
        return;
    }
    let Ok((source, epoch, active_handle)) = sources.single() else {
        return;
    };
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    poll.attempts_remaining -= 1;
    poll.in_flight = true;
    commands.spawn((
        Operation::bundle("mobile.chat.models").unwrap().running(),
        OperationRetained,
        ModelsReadOp {
            source,
            source_epoch: epoch.0,
            session_generation: generation.0,
        },
        ReadModelsJob {
            handle,
            sid: session_id.clone(),
        },
    ));
}

fn adopt_models(
    ops: Query<(Entity, &ModelsReadOp, &ReadModelsReceipt)>,
    mut roots: Query<(Entity, &SessionGeneration, &mut ModelPollState), With<MobileRoot>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    clock: Res<Clock>,
    mut models_writer: MessageWriter<Models>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &ops {
        commands
            .entity(entity)
            .remove::<ReadModelsReceipt>()
            .remove::<ModelsReadOp>()
            .remove::<OperationRetained>();
        let Ok((root_entity, generation, mut poll)) = roots.single_mut() else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .get(op.source)
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        if !valid_source || generation.0 != op.session_generation {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        poll.in_flight = false;
        match &receipt.error {
            None => {
                poll.completed = true;
                models_writer.write(Models(vmux_api::session::RemoteModelState::from(receipt)));
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Some(ApiError::Unauthorized) => {
                poll.completed = true;
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.source_epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            Some(ApiError::NotFound) => {
                poll.completed = true;
                commands.entity(entity).insert(OperationState::Failed);
            }
            Some(ApiError::Message(_)) => {
                commands
                    .entity(root_entity)
                    .insert(Deadline::<ModelPoll>::at(
                        vmux_ecs::time::ClockOps(&clock).deadline(ModelPollState::RETRY_INTERVAL),
                    ));
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}
