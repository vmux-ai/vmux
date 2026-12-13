use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, SharedMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{Cwd, EntityTarget};
use vmux_session::event::ChatApproval;
use vmux_session::{AgentId, RunState, Session, SessionId};

use crate::approval::{Grants, Remember, StoreRequested};
use crate::host::event::{AgentApprovalReply, ApprovalDecision};

pub(super) struct ApprovalPlugin;

impl bevy_app::prelude::Plugin for ApprovalPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::approval::ApprovalPlugin>() {
            app.add_plugins(crate::approval::ApprovalPlugin);
        }
        app.add_plugins(crate::approval::sync::ApprovalSyncPlugin)
            .add_message::<ServiceRequest>()
            .add_systems(Startup, spawn)
            .add_observer(receive)
            .add_observer(reply)
            .add_systems(
                Update,
                auto_allow
                    .after(crate::approval::Resolve)
                    .before(vmux_session::TranscriptReadySet),
            );
    }
}

fn spawn(mut stores: ResMut<Messages<StoreRequested>>) {
    if !stores.is_empty() {
        return;
    }
    stores.write(StoreRequested(
        vmux_ecs::profile::ProfilePaths::current()
            .profile()
            .join("agent-approvals.json"),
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
            Option<&vmux_session::RunApproval>,
            &SessionId,
            &AgentId,
            &Cwd,
        ),
        With<Session>,
    >,
    grants: Grants,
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
        && let Some(file) = grants.active()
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
        .remove::<vmux_session::RunApproval>();
}

fn auto_allow(
    mut sessions: Query<
        (
            Entity,
            &SessionId,
            &mut RunState,
            Option<&vmux_session::RunApproval>,
        ),
        With<Session>,
    >,
    grants: Grants,
    mut service: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for (session, id, mut state, approval) in &mut sessions {
        if !matches!(*state, RunState::AwaitingApproval) {
            continue;
        }
        let Some(approval) = approval else {
            continue;
        };
        if !grants.allows(session, &approval.name) {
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
            .remove::<vmux_session::RunApproval>();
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
