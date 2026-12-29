use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, SharedMessage};
use vmux_contract::session::event::ChatApproval;
use vmux_contract::session::{AgentId, RunState, Session, SessionId};
use vmux_ecs::{Active, Cwd, EntityTarget};
use vmux_transport::ServiceRequest;

use crate::approval::{File, GrantKey, Remember, SessionGrantKeys, StoreRequested};
use crate::host::event::{AgentApprovalReply, ApprovalDecision};

pub(super) struct ApprovalPlugin;

impl Plugin for ApprovalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::approval::ApprovalPlugin,
            crate::approval::sync::ApprovalSyncPlugin,
        ))
        .add_message::<ServiceRequest>()
        .add_systems(Startup, spawn)
        .add_observer(receive)
        .add_observer(reply)
        .add_systems(
            Update,
            auto_allow
                .after(crate::approval::Resolve)
                .after(vmux_ecs::SessionSet::ApprovalProjection)
                .before(vmux_ecs::SessionSet::TranscriptReady),
        );
    }
}

fn spawn(mut stores: ResMut<Messages<StoreRequested>>) {
    if !stores.is_empty() {
        return;
    }
    stores.write(StoreRequested(
        vmux_profile::Paths::current().storage().agent_approvals(),
    ));
}

fn receive(
    trigger: On<vmux_ecs::UiEvent<ChatApproval>>,
    child_of: Query<&ChildOf>,
    targets: Query<&EntityTarget<Session>>,
    mut commands: Commands,
) {
    let Ok(parent) = child_of.get(trigger.event().page) else {
        return;
    };
    let Ok(target) = targets.get(parent.parent()) else {
        return;
    };
    commands.trigger(AgentApprovalReply {
        session: vmux_ecs::EntityTargetOps(*target).entity(),
        call_id: trigger.event().payload.call_id.clone(),
        decision: trigger.event().payload.decision,
    });
}

fn reply(
    trigger: On<AgentApprovalReply>,
    mut sessions: Query<
        (
            &mut RunState,
            Option<&vmux_contract::session::RunApproval>,
            &SessionId,
            &AgentId,
            &Cwd,
        ),
        With<Session>,
    >,
    files: Query<Entity, (With<File>, With<Active>)>,
    mut remembered: MessageWriter<Remember>,
    mut service: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let reply = trigger.event();
    let Ok((mut state, approval, id, agent, cwd)) = sessions.get_mut(reply.session) else {
        return;
    };
    if !matches!(*state, RunState::AwaitingApproval) {
        return;
    }
    let Some(approval) = approval else {
        return;
    };
    if approval.call_id != reply.call_id {
        return;
    }
    if reply.decision == ApprovalDecision::AllowAlways
        && !ApprovalToolName(&approval.name).is_generic_fallback()
        && let Some(file) = files.iter().next()
    {
        remembered.write(Remember {
            file,
            session: reply.session,
            agent: agent.clone(),
            cwd: cwd.clone(),
            tool: approval.name.clone(),
        });
    }
    service.write(ServiceRequest(ClientMessage::Shared(
        SharedMessage::AgentApprove {
            sid: id.0.clone(),
            call_id: reply.call_id.clone(),
            decision: reply.decision,
        },
    )));
    *state = RunState::Streaming;
    commands
        .entity(reply.session)
        .remove::<vmux_contract::session::RunApproval>();
}

fn auto_allow(
    mut sessions: Populated<
        (
            Entity,
            &SessionId,
            &AgentId,
            &Cwd,
            &mut RunState,
            Option<&vmux_contract::session::RunApproval>,
            Option<&SessionGrantKeys>,
        ),
        With<Session>,
    >,
    mut service: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for (session, id, agent, cwd, mut state, approval, grants) in &mut sessions {
        if !matches!(*state, RunState::AwaitingApproval) {
            continue;
        }
        let Some(approval) = approval else {
            continue;
        };
        let key = GrantKey(&approval.name).value();
        let allowed = !key.is_empty()
            && grants.is_some_and(|grants| {
                grants.agent == agent.0 && grants.cwd == cwd.0 && grants.keys.contains(&key)
            });
        if !allowed {
            continue;
        }
        service.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentApprove {
                sid: id.0.clone(),
                call_id: approval.call_id.clone(),
                decision: ApprovalDecision::AllowAlways,
            },
        )));
        *state = RunState::Streaming;
        commands
            .entity(session)
            .remove::<vmux_contract::session::RunApproval>();
    }
}

struct ApprovalToolName<'a>(&'a str);

impl ApprovalToolName<'_> {
    fn is_generic_fallback(&self) -> bool {
        matches!(
            self.0.trim().to_ascii_lowercase().as_str(),
            "use tool"
                | "read data"
                | "edit files"
                | "delete files"
                | "move files"
                | "search"
                | "execute command"
                | "think"
                | "fetch data"
                | "switch mode"
        )
    }
}

#[cfg(test)]
mod tests;
