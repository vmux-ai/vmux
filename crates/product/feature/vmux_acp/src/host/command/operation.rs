use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{
    AgentCommandResult, AgentFileSearch, AgentFileTouched, AgentListAgents, AgentNewChat,
    AgentPayload, AgentTurnEnded,
};
use vmux_contract::agent::{AgentCommandResponse, AgentReply, AgentRequestReady};
use vmux_contract::session::surface::StartRequest;
use vmux_contract::session::{Created, SessionId};
use vmux_ecs::{OperationBundle, PageOpenTarget};

use super::CommandSet;
use crate::host::acp::installed::InstalledAgent;
use crate::host::acp::registry::RegistryAgent;
use vmux_contract::session::Route as SessionRoute;

pub(super) struct OperationPlugin;

impl Plugin for OperationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<vmux_contract::session::mutation::Rejected>()
            .add_observer(open_created_session)
            .add_systems(
                Update,
                (
                    acknowledge_file_touched,
                    acknowledge_file_search,
                    acknowledge_turn_ended,
                    create_session,
                    reject_created_session,
                    list_agents,
                )
                    .in_set(CommandSet::Commands)
                    .after(crate::host::acp::installed::InstalledSet)
                    .after(vmux_contract::agent::AgentRequestDispatchSet),
            );
    }
}

#[derive(Component)]
struct PendingSessionCreation {
    request_id: vmux_api::protocol::AgentRequestId,
}

fn open_created_session(
    trigger: On<Created>,
    pending: Query<(Entity, &SessionId, &PendingSessionCreation)>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    let created_id = &trigger.event().id;
    for (entity, session_id, creation) in &pending {
        if session_id != created_id {
            continue;
        }
        responses.write(AgentReply::new(creation.request_id).ok());
        commands.entity(entity).despawn();
    }
}

fn reject_created_session(
    mut rejected: PopulatedMessageReader<vmux_contract::session::mutation::Rejected>,
    pending: Query<(Entity, &SessionId, &PendingSessionCreation)>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for rejection in rejected.read() {
        for (entity, session_id, creation) in &pending {
            if session_id != &rejection.session {
                continue;
            }
            responses.write(AgentReply::new(creation.request_id).response(
                AgentCommandResult::Error(format!(
                    "create session rejected: {:?}",
                    rejection.reason
                )),
            ));
            commands.entity(entity).despawn();
        }
    }
}

fn acknowledge_file_touched(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        if matches!(
            AgentPayload::<Option<AgentFileTouched>>::try_from(&request.request),
            Ok(AgentPayload(Some(_)))
        ) {
            responses.write(AgentReply::new(request.request_id).ok());
        }
    }
}

fn acknowledge_file_search(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        if matches!(
            AgentPayload::<Option<AgentFileSearch>>::try_from(&request.request),
            Ok(AgentPayload(Some(_)))
        ) {
            responses.write(AgentReply::new(request.request_id).ok());
        }
    }
}

fn acknowledge_turn_ended(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        if matches!(
            AgentPayload::<Option<AgentTurnEnded>>::try_from(&request.request),
            Ok(AgentPayload(Some(_)))
        ) {
            responses.write(AgentReply::new(request.request_id).ok());
        }
    }
}

fn create_session(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    contributed_pages: Query<&vmux_feature::command::ContributedPage>,
    mut session_requests: MessageWriter<StartRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentNewChat>>::try_from(&request.request)
        else {
            continue;
        };
        let result = match vmux_feature::command::ContributedPromptUrl::from((
            contributed_pages.iter(),
            payload.agent_url.as_deref(),
        ))
        .0
        .and_then(|url| {
            SessionRoute::requested_agent_id(&url)
                .map(|agent| (url, vmux_contract::session::AgentId(agent)))
        }) {
            Some((_, agent)) => {
                let create = StartRequest::from_prompt(
                    payload.prompt,
                    std::path::PathBuf::new(),
                    agent,
                    PageOpenTarget::NewStack,
                    Vec::new(),
                );
                let id = create.create.id.clone();
                session_requests.write(create);
                commands.spawn((
                    OperationBundle::try_new("acp.command.create-session")
                        .unwrap()
                        .running(),
                    id,
                    PendingSessionCreation {
                        request_id: request.request_id,
                    },
                ));
                continue;
            }
            None => AgentCommandResult::Error("no agent is installed".to_string()),
        };
        responses.write(AgentReply::new(request.request_id).response(result));
    }
}

fn list_agents(
    mut requests: PopulatedMessageReader<AgentRequestReady>,
    catalog: Query<&RegistryAgent, With<InstalledAgent>>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let Ok(AgentPayload(Some(AgentListAgents))) =
            AgentPayload::<Option<AgentListAgents>>::try_from(&request.request)
        else {
            continue;
        };
        let mut agents = Vec::new();
        for agent in &catalog {
            agents.push(vmux_api::session::RemoteAgent {
                id: agent.id.clone(),
                name: agent.name.clone(),
                url: SessionRoute::manager_for_agent("vmux", &agent.id),
                icon: agent.icon.clone().unwrap_or_default(),
            });
        }
        let result = match serde_json::to_string(&agents) {
            Ok(json) => AgentCommandResult::Text(json),
            Err(error) => AgentCommandResult::Error(format!("list_agents: {error}")),
        };
        responses.write(AgentReply::new(request.request_id).response(result));
    }
}
