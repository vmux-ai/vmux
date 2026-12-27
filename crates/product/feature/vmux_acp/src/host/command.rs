use crate::host::event::CommandOrigin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentNotify, AgentPayload};
use vmux_contract::agent::AgentRequestReady;
use vmux_contract::agent::{AgentCommandResponse, AgentReply};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_transport::ServiceMessageSet;

mod operation;
mod tool_call;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommandSet {
    ToolCalls,
    Commands,
}

pub(super) struct CommandPlugin;

impl Plugin for CommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            operation::OperationPlugin,
            tool_call::ToolCallPlugin,
        ))
        .add_message::<AgentCommandResponse>()
        .configure_sets(
            Update,
            (CommandSet::ToolCalls, CommandSet::Commands)
                .chain()
                .in_set(DomainSet::Command)
                .after(ServiceMessageSet),
        )
        .add_systems(
            Update,
            notify
                .in_set(CommandSet::Commands)
                .after(vmux_contract::agent::AgentRequestDispatchSet),
        );
    }
}

fn notify(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    agents: Query<(
        Entity,
        &vmux_contract::team::Agent,
        Option<&vmux_ecs::ProcessId>,
    )>,
    user: Query<Entity, With<vmux_contract::team::User>>,
    mut attention: MessageWriter<vmux_contract::notify::AgentAttention>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentNotify>>::try_from(&request.request)
        else {
            continue;
        };
        let caller = match &request.origin {
            CommandOrigin::Agent {
                anchor: Some(pid), ..
            } => agents
                .iter()
                .find(|(_, _, process)| process.is_some_and(|process| process == pid))
                .map(|(entity, _, _)| entity),
            CommandOrigin::Agent { sid: Some(sid), .. } if !sid.is_empty() => agents
                .iter()
                .find(|(_, agent, _)| &agent.sid == sid)
                .map(|(entity, _, _)| entity),
            CommandOrigin::User => user.single().ok(),
            _ => None,
        };
        let result = match caller {
            Some(caller) => {
                attention.write(vmux_contract::notify::AgentAttention {
                    entity: caller,
                    title: payload.title.clone(),
                    body: payload.body.clone(),
                });
                AgentCommandResult::Ok
            }
            None => AgentCommandResult::Error("notify: caller not found".to_string()),
        };
        responses.write(AgentReply::new(request.request_id).response(result));
    }
}
