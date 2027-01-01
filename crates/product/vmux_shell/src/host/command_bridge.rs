use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
    CommandOrigin,
};
use vmux_contract::event::DeepLinkReceived;
use vmux_contract::team::{Agent, User};
use vmux_contract::{Url, VisitCount};
use vmux_ecs::{JsonArguments, LastVisitedAt, PageMetadata};
use vmux_manifest::command::{
    CommandBarOpenRequest, CommandBarVisitedUrl, CommandCaller, CommandDefinition,
    CommandInvocation, WriteCommandBarSnapshots,
};

use super::command_tool::{AgentInvokeCommand, CommandToolPlugin};

pub(super) struct CommandBridgePlugin;

impl Plugin for CommandBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            CommandToolPlugin,
            AgentRequestRoutePlugin::<AgentInvokeCommand>::default(),
        ))
        .add_observer(on_deep_link)
        .add_systems(
            Update,
            invoke
                .pipe(apply_agent_invocations)
                .after(AgentRequestRouteSet),
        )
        .add_systems(Update, sync_visited_urls.before(WriteCommandBarSnapshots));
    }
}

fn on_deep_link(
    trigger: On<DeepLinkReceived>,
    mut command_bar: MessageWriter<CommandBarOpenRequest>,
) {
    if let DeepLinkIntent::RunPrompt { prompt, .. } = &trigger.0 {
        command_bar.write(CommandBarOpenRequest::from(prompt.clone()));
    }
}

fn sync_visited_urls(
    urls: Query<
        (
            Entity,
            &PageMetadata,
            &VisitCount,
            &LastVisitedAt,
            Option<&mut CommandBarVisitedUrl>,
        ),
        (
            With<Url>,
            Or<(
                Added<Url>,
                Changed<PageMetadata>,
                Changed<VisitCount>,
                Changed<LastVisitedAt>,
            )>,
        ),
    >,
    mut removed: RemovedComponents<Url>,
    mut commands: Commands,
) {
    for entity in removed.read() {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.remove::<CommandBarVisitedUrl>();
        }
    }
    for (entity, metadata, visit_count, last_visited_at, existing) in urls {
        let next = CommandBarVisitedUrl {
            url: metadata.url.clone(),
            title: metadata.title.clone(),
            visit_count: visit_count.0,
            last_visited_at: last_visited_at.0,
        };
        if let Some(mut existing) = existing {
            if *existing != next {
                *existing = next;
            }
        } else {
            commands.entity(entity).insert(next);
        }
    }
}

fn invoke(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentInvokeCommand>>,
    definitions: Query<&CommandDefinition>,
    agents: Query<(Entity, &Agent, Option<&vmux_ecs::ProcessId>)>,
    user: Query<Entity, With<User>>,
) -> (Vec<CommandInvocation>, Vec<AgentCommandResponse>) {
    let mut emitted_invocations = Vec::new();
    let mut emitted_responses = Vec::new();
    for request in requests.read() {
        let args = match Value::try_from(&request.payload.args)
            .map_err(|error| format!("invalid JSON arguments: {error}"))
            .and_then(JsonArguments::try_from)
        {
            Ok(args) => args.0,
            Err(message) => {
                emitted_responses.push(AgentCommandResponse::from((
                    request.reply,
                    AgentCommandResult::Error(message),
                )));
                continue;
            }
        };
        let caller = match &request.origin {
            CommandOrigin::Agent {
                anchor: Some(pid), ..
            } => agents
                .iter()
                .find(|(_, _, process)| process.as_ref().is_some_and(|process| *process == pid))
                .map(|(entity, _, _)| entity),
            CommandOrigin::Agent { sid: Some(sid), .. } if !sid.is_empty() => agents
                .iter()
                .find(|(_, agent, _)| agent.sid.as_str() == sid.as_str())
                .map(|(entity, _, _)| entity),
            CommandOrigin::User => user.single().ok(),
            _ => None,
        }
        .unwrap_or(Entity::PLACEHOLDER);
        let Some(definition) = definitions.iter().find(|definition| {
            definition.id == request.payload.id
                || definition
                    .aliases
                    .iter()
                    .any(|alias| alias == &request.payload.id)
        }) else {
            emitted_responses.push(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error(format!("unknown app command: {}", request.payload.id)),
            )));
            continue;
        };
        let kind = if matches!(request.origin, CommandOrigin::Agent { .. }) {
            CommandCaller::Agent
        } else {
            CommandCaller::User
        };
        let result = CommandInvocation::try_from((definition, caller, args, kind));
        match result {
            Ok(invocation) => {
                emitted_invocations.push(invocation);
                emitted_responses.push(AgentCommandResponse::from(request.reply));
            }
            Err(error) => {
                emitted_responses.push(AgentCommandResponse::from((
                    request.reply,
                    AgentCommandResult::Error(error.to_string()),
                )));
            }
        }
    }
    (emitted_invocations, emitted_responses)
}

fn apply_agent_invocations(
    In((emitted_invocations, emitted_responses)): In<(
        Vec<CommandInvocation>,
        Vec<AgentCommandResponse>,
    )>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for invocation in emitted_invocations {
        invocations.write(invocation);
    }
    for response in emitted_responses {
        responses.write(response);
    }
}
