use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::event::EntityEvent;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::observer::On;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use vmux_api::session::{ClientOpId, SessionId};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{Operation, OperationError, OperationRetained, OperationState};
use vmux_ui::i18n::translate;

use super::{OpenSession, SessionAdmitPhase, StartChatRequest};
use crate::client::catalog::{ReconcileSessions, RemoteSessionItem};
use crate::client::connection::{
    ActiveConnectionHandle, ClientOperationSequence, ConnectionNotice, ConnectionSource,
    MobileRoot, SourceEpoch, SourceUnauthorized,
};
use crate::client::io::{
    ApiError, CreateChatJob, CreateChatReceipt, ReadSessionsJob, ReadSessionsReceipt,
};
use crate::client::{DecideSet, MaterializeAdoptSet};

pub(super) struct SessionLaunchPlugin;

struct StartChatPoll;

impl BevyPlugin for SessionLaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<StartChatPoll>::default())
            .add_observer(finish_start_chat)
            .add_systems(
                PreUpdate,
                admit_start_chat.in_set(SessionAdmitPhase::Launch),
            )
            .add_systems(
                PreUpdate,
                (adopt_create_chat, adopt_start_chat_poll)
                    .chain()
                    .in_set(MaterializeAdoptSet),
            )
            .add_systems(PreUpdate, poll_created.in_set(DecideSet));
    }
}

#[derive(Component)]
struct StartChatOperation {
    source: Entity,
    epoch: u64,
    created_session_id: Option<SessionId>,
    attempts_remaining: u8,
    polling: bool,
}

impl StartChatOperation {
    const POLL_ATTEMPTS: u8 = 40;
    const POLL_INTERVAL: Duration = Duration::from_millis(250);
}

#[derive(EntityEvent)]
struct FinishStartChat {
    #[event_target]
    entity: Entity,
    state: OperationState,
    error: Option<String>,
}

fn finish_start_chat(trigger: On<FinishStartChat>, mut commands: Commands) {
    let event = trigger.event();
    let mut entity_cmd = commands.entity(event.entity);
    entity_cmd
        .remove::<StartChatOperation>()
        .remove::<Deadline<StartChatPoll>>()
        .remove::<OperationRetained>()
        .insert(event.state);
    if let Some(message) = event.error.clone()
        && let Ok(op_error) = OperationError::new(message)
    {
        entity_cmd.insert(op_error);
    }
}

fn admit_start_chat(
    mut requests: MessageReader<StartChatRequest>,
    mut roots: Query<&mut ClientOperationSequence, With<MobileRoot>>,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = roots.single_mut() else {
        return;
    };
    let Ok((source, epoch, active_handle)) = sources.single() else {
        return;
    };
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    for request in requests.read() {
        let text = request.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        sequence.0 += 1;
        let client_op_id =
            ClientOpId::try_from(format!("mobile-op-{}", sequence.0)).expect("valid client op id");
        commands.spawn((
            Operation::bundle("mobile.session.create")
                .unwrap()
                .running(),
            OperationRetained,
            StartChatOperation {
                source,
                epoch: epoch.0,
                created_session_id: None,
                attempts_remaining: StartChatOperation::POLL_ATTEMPTS,
                polling: false,
            },
            CreateChatJob {
                handle: handle.clone(),
                client_op_id,
                text,
                agent_url: request.agent_url.clone(),
            },
        ));
    }
}

fn adopt_create_chat(
    mut ops: Query<(Entity, &mut StartChatOperation, &CreateChatReceipt)>,
    mut sources: Query<(&SourceEpoch, &mut ConnectionNotice), With<ConnectionSource>>,
    catalog: Query<(&ChildOf, &SessionId), With<RemoteSessionItem>>,
    mut openings: MessageWriter<OpenSession>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, mut op, receipt) in &mut ops {
        commands.entity(entity).remove::<CreateChatReceipt>();
        let Ok((epoch, mut notice)) = sources.get_mut(op.source) else {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        };
        if epoch.0 != op.epoch {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        }
        match &receipt.0 {
            Ok(created_id) => {
                let exists = catalog
                    .iter()
                    .any(|(parent, sid)| parent.parent() == op.source && sid == created_id);
                if exists {
                    openings.write(OpenSession(created_id.clone()));
                    commands.trigger(FinishStartChat {
                        entity,
                        state: OperationState::Succeeded,
                        error: None,
                    });
                } else {
                    op.created_session_id = Some(created_id.clone());
                }
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.epoch,
                });
                commands.trigger(FinishStartChat {
                    entity,
                    state: OperationState::Failed,
                    error: None,
                });
            }
            Err(error) => {
                let message = error.to_string();
                notice.0 = message.clone();
                commands.trigger(FinishStartChat {
                    entity,
                    state: OperationState::Failed,
                    error: Some(message),
                });
            }
        }
    }
}

fn poll_created(
    mut ops: Query<(
        Entity,
        &mut StartChatOperation,
        Option<&Deadline<StartChatPoll>>,
    )>,
    sources: Query<(&SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, mut op, deadline) in &mut ops {
        let Some(_) = op.created_session_id.as_ref() else {
            continue;
        };
        if op.polling || deadline.is_some_and(|deadline| clock.now() < deadline.at) {
            continue;
        }
        let Ok((epoch, active_handle)) = sources.get(op.source) else {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        };
        if epoch.0 != op.epoch {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        }
        let Some(handle) = active_handle.0.clone() else {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        };
        if op.attempts_remaining == 0 {
            let message = translate("mobile-error-stack-missing");
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Failed,
                error: Some(message),
            });
            continue;
        }
        op.attempts_remaining -= 1;
        op.polling = true;
        commands.entity(entity).insert(ReadSessionsJob { handle });
    }
}

fn adopt_start_chat_poll(
    mut ops: Query<(Entity, &mut StartChatOperation, &ReadSessionsReceipt)>,
    mut sources: Query<(&SourceEpoch, &mut ConnectionNotice), With<ConnectionSource>>,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut openings: MessageWriter<OpenSession>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, mut op, receipt) in &mut ops {
        commands.entity(entity).remove::<ReadSessionsReceipt>();
        op.polling = false;
        let Ok((epoch, mut notice)) = sources.get_mut(op.source) else {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        };
        if epoch.0 != op.epoch {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        }
        let Some(target_id) = op.created_session_id.clone() else {
            commands.trigger(FinishStartChat {
                entity,
                state: OperationState::Canceled,
                error: None,
            });
            continue;
        };
        match &receipt.0 {
            Ok(sessions) => {
                reconcile.write(ReconcileSessions {
                    source: op.source,
                    epoch: op.epoch,
                    sessions: sessions.clone(),
                });
                let found = sessions.iter().any(|candidate| candidate.id == target_id);
                if found {
                    openings.write(OpenSession(target_id));
                    commands.trigger(FinishStartChat {
                        entity,
                        state: OperationState::Succeeded,
                        error: None,
                    });
                } else if op.attempts_remaining == 0 {
                    let message = translate("mobile-error-stack-missing");
                    notice.0 = message.clone();
                    commands.trigger(FinishStartChat {
                        entity,
                        state: OperationState::Failed,
                        error: Some(message),
                    });
                } else {
                    commands
                        .entity(entity)
                        .insert(Deadline::<StartChatPoll>::at(
                            clock.deadline(StartChatOperation::POLL_INTERVAL),
                        ));
                }
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.epoch,
                });
                commands.trigger(FinishStartChat {
                    entity,
                    state: OperationState::Failed,
                    error: None,
                });
            }
            Err(_) => {
                if op.attempts_remaining == 0 {
                    let message = translate("mobile-error-stack-missing");
                    notice.0 = message.clone();
                    commands.trigger(FinishStartChat {
                        entity,
                        state: OperationState::Failed,
                        error: Some(message),
                    });
                } else {
                    commands
                        .entity(entity)
                        .insert(Deadline::<StartChatPoll>::at(
                            clock.deadline(StartChatOperation::POLL_INTERVAL),
                        ));
                }
            }
        }
    }
}
