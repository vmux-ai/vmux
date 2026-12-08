use std::time::{Duration, Instant};

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res, SystemParam};
use vmux_api::session::SessionId;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{Operation, OperationError, OperationRetained, OperationState};
use vmux_ui::i18n::translate;

use super::{OpenSession, SessionAdmitPhase, StartChatRequest};
use crate::client::catalog::{ReconcileSessions, RemoteSessionItem};
use crate::client::connection::{
    ActiveConnectionHandle, ClientOperationSequence, ConnectionNotice, ConnectionSource,
    MobileRoot, SourceEpoch, SourceUnauthorized,
};
use crate::client::io::{CreateChatJob, CreateChatReceipt, ReadSessionsJob, ReadSessionsReceipt};
use crate::client::{DecideSet, MaterializeSet};
use crate::driver::remote::ApiError;

pub(super) struct SessionLaunchPlugin;

struct StartChatPoll;

impl BevyPlugin for SessionLaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<StartChatPoll>::default())
            .add_systems(
                PreUpdate,
                admit_start_chat.in_set(SessionAdmitPhase::Launch),
            )
            .add_systems(
                PreUpdate,
                (adopt_create_chat, adopt_start_chat_poll)
                    .chain()
                    .in_set(MaterializeSet),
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
    next_poll_at: Instant,
    polling: bool,
}

impl StartChatOperation {
    const POLL_ATTEMPTS: u8 = 40;
    const POLL_INTERVAL: Duration = Duration::from_millis(250);
}

#[derive(SystemParam)]
struct StartChatCommands<'w, 's> {
    commands: Commands<'w, 's>,
}

impl StartChatCommands<'_, '_> {
    fn finish(&mut self, entity: Entity, state: OperationState, error: Option<String>) {
        let mut entity_cmd = self.commands.entity(entity);
        entity_cmd
            .remove::<StartChatOperation>()
            .remove::<OperationRetained>()
            .insert(state);
        if let Some(message) = error
            && let Ok(op_error) = OperationError::new(message)
        {
            entity_cmd.insert(op_error);
        }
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
        let client_op_id = crate::client::connection::ConnectionOps::next_op_id(&mut sequence);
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
                next_poll_at: Instant::now(),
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
    mut ops_cmd: StartChatCommands,
) {
    for (entity, mut op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<CreateChatReceipt>();
        let Ok((epoch, mut notice)) = sources.get_mut(op.source) else {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        }
        match &receipt.0 {
            Ok(created_id) => {
                let exists = catalog
                    .iter()
                    .any(|(parent, sid)| parent.parent() == op.source && sid == created_id);
                if exists {
                    openings.write(OpenSession(created_id.clone()));
                    ops_cmd.finish(entity, OperationState::Succeeded, None);
                } else {
                    op.created_session_id = Some(created_id.clone());
                    op.next_poll_at = Instant::now();
                }
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.epoch,
                });
                ops_cmd.finish(entity, OperationState::Failed, None);
            }
            Err(error) => {
                let message = error.to_string();
                notice.0 = message.clone();
                ops_cmd.finish(entity, OperationState::Failed, Some(message));
            }
        }
    }
}

fn poll_created(
    mut ops: Query<(Entity, &mut StartChatOperation)>,
    sources: Query<(&SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    mut ops_cmd: StartChatCommands,
) {
    let now = Instant::now();
    for (entity, mut op) in &mut ops {
        let Some(_) = op.created_session_id.as_ref() else {
            continue;
        };
        if op.polling || now < op.next_poll_at {
            continue;
        }
        let Ok((epoch, active_handle)) = sources.get(op.source) else {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        }
        let Some(handle) = active_handle.0.clone() else {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        };
        if op.attempts_remaining == 0 {
            let message = translate("mobile-error-stack-missing");
            ops_cmd.finish(entity, OperationState::Failed, Some(message));
            continue;
        }
        op.attempts_remaining -= 1;
        op.polling = true;
        ops_cmd
            .commands
            .entity(entity)
            .insert(ReadSessionsJob { handle });
    }
}

fn adopt_start_chat_poll(
    mut ops: Query<(Entity, &mut StartChatOperation, &ReadSessionsReceipt)>,
    mut sources: Query<(&SourceEpoch, &mut ConnectionNotice), With<ConnectionSource>>,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut openings: MessageWriter<OpenSession>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut ops_cmd: StartChatCommands,
) {
    for (entity, mut op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<ReadSessionsReceipt>();
        op.polling = false;
        let Ok((epoch, mut notice)) = sources.get_mut(op.source) else {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.finish(entity, OperationState::Canceled, None);
            continue;
        }
        let Some(target_id) = op.created_session_id.clone() else {
            ops_cmd.finish(entity, OperationState::Canceled, None);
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
                    ops_cmd.finish(entity, OperationState::Succeeded, None);
                } else if op.attempts_remaining == 0 {
                    let message = translate("mobile-error-stack-missing");
                    notice.0 = message.clone();
                    ops_cmd.finish(entity, OperationState::Failed, Some(message));
                } else {
                    op.next_poll_at = Instant::now() + StartChatOperation::POLL_INTERVAL;
                    ops_cmd
                        .commands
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
                ops_cmd.finish(entity, OperationState::Failed, None);
            }
            Err(_) => {
                if op.attempts_remaining == 0 {
                    let message = translate("mobile-error-stack-missing");
                    notice.0 = message.clone();
                    ops_cmd.finish(entity, OperationState::Failed, Some(message));
                } else {
                    op.next_poll_at = Instant::now() + StartChatOperation::POLL_INTERVAL;
                    ops_cmd
                        .commands
                        .entity(entity)
                        .insert(Deadline::<StartChatPoll>::at(
                            clock.deadline(StartChatOperation::POLL_INTERVAL),
                        ));
                }
            }
        }
    }
}
