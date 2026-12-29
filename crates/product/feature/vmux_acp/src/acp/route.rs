use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, IntoScheduleConfigs, Query, SystemSet};
use vmux_contract::session::SessionId;

use super::projection::RecordUserMessage;
use super::{
    AcpApprovalInput, AcpAuthInput, AcpCancelInput, AcpConfigInput, AcpPromptInput, ApproveAcpTool,
    AuthenticateAcpSession, CancelAcpSession, RuntimePhase, SendAcpPrompt, SetAcpConfig,
};
use crate::acp::transport::{AcpApprovalCommand, AcpConfigCommand, AcpPromptCommand};

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Session, Phase::Control)
                .chain()
                .in_set(RuntimePhase::Route),
        )
        .add_systems(
            Update,
            (prompts, approvals, configs).chain().in_set(Phase::Session),
        )
        .add_systems(Update, (auths, cancels).chain().in_set(Phase::Control));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Session,
    Control,
}

fn prompts(
    sessions: Query<(Entity, &SessionId, &AcpPromptInput)>,
    mut requests: Query<(Entity, &mut SendAcpPrompt)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut accepted = false;
        for (session, sid, input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            let text = std::mem::take(&mut request.text);
            let attachments = std::mem::take(&mut request.attachments);
            accepted = input
                .0
                .send(AcpPromptCommand {
                    text: text.clone(),
                    context: request.context.take(),
                    attachments: attachments.clone(),
                    preferred_mode: request.preferred_mode.take(),
                })
                .is_ok();
            if accepted && (!text.trim().is_empty() || !attachments.is_empty()) {
                commands.trigger(RecordUserMessage {
                    session,
                    text,
                    attachments,
                });
            }
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}

fn approvals(
    sessions: Query<(&SessionId, &AcpApprovalInput)>,
    mut requests: Query<(Entity, &mut ApproveAcpTool)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut accepted = false;
        for (sid, input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            accepted = input
                .0
                .send(AcpApprovalCommand {
                    call_id: std::mem::take(&mut request.call_id),
                    decision: request.decision,
                })
                .is_ok();
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}

fn configs(
    sessions: Query<(&SessionId, &AcpConfigInput)>,
    mut requests: Query<(Entity, &mut SetAcpConfig)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut accepted = false;
        for (sid, input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            accepted = input
                .0
                .send(AcpConfigCommand {
                    request_id: request.request_id,
                    config_id: request.config_id.take(),
                    value: std::mem::take(&mut request.value),
                })
                .is_ok();
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}

fn auths(
    sessions: Query<(&SessionId, &AcpAuthInput)>,
    mut requests: Query<(Entity, &mut AuthenticateAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut accepted = false;
        for (sid, input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            accepted = input.0.send(std::mem::take(&mut request.method_id)).is_ok();
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}

fn cancels(
    sessions: Query<(&SessionId, &AcpCancelInput)>,
    mut requests: Query<(Entity, &mut CancelAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut accepted = false;
        for (sid, input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            accepted = input.0.send(()).is_ok();
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}
