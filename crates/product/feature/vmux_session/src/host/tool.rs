use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::json;
use vmux_api::BinEvent;
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, ApprovalDecision, ClientMessage,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_ecs::{ProcessAnchor, ToolCallSet, ToolQuerySet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_session::{AgentId, RunApproval, RunError, RunState, Session, SessionId, Transcripts};
use vmux_tool::{
    AddedTool, ToolCommand, ToolInputPlugin, ToolQuery, ToolQueryHandled, ToolQueryRequest,
};

use super::compare::{AgentCompareSessions, ComparePlan};
use super::session::{
    AgentRequestUserChoice, AgentSessionApprove, AgentSessionStatus, AgentSetSessionTitle,
    AgentStartSession,
};

pub struct ChatToolPlugin;

impl Plugin for ChatToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<RequestUserChoiceTool>::default(),
            ToolInputPlugin::<SetSessionTitleTool>::default(),
            ToolInputPlugin::<StartSessionTool>::default(),
            ToolInputPlugin::<SessionStatusTool>::default(),
            ToolInputPlugin::<SessionApproveTool>::default(),
            ToolInputPlugin::<CompareSessionsTool>::default(),
        ))
        .add_message::<ToolQueryRequest>()
        .add_message::<ToolQueryHandled>()
        .add_message::<ServiceRequest>()
        .add_systems(
            Update,
            (
                request_user_choice,
                set_title,
                start,
                compare,
                status,
                approve,
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            Update,
            route_queries
                .in_set(ToolQuerySet::Route)
                .after(ServiceMessageSet),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestUserChoiceTool {
    question: String,
    options: Vec<String>,
}

struct ChoiceText<'a>(&'a str);

impl ChoiceText<'_> {
    fn non_empty(self) -> Option<String> {
        let trimmed = self.0.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSessionTitleTool {
    title: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartSessionTool {
    prompt: String,
    agent: String,
    cwd: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusTool {
    sid: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionApproveTool {
    sid: String,
    call_id: Option<String>,
    decision: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompareSessionsTool {
    prompt: String,
    agents: Vec<String>,
    cwd: Option<String>,
}

fn request_user_choice(
    mut commands: Commands,
    requests: Populated<
        (
            Entity,
            &Name,
            Option<&ProcessAnchor>,
            &RequestUserChoiceTool,
        ),
        Added<RequestUserChoiceTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str())
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
                let question = ChoiceText(&args.question)
                    .non_empty()
                    .ok_or("request_user_choice.question is empty")?;
                let mut options = Vec::with_capacity(args.options.len());
                for option in &args.options {
                    let Some(value) = ChoiceText(option).non_empty() else {
                        return Err("request_user_choice options must be non-empty strings".into());
                    };
                    options.push(value);
                }
                if !(2..=9).contains(&options.len()) {
                    return Err("request_user_choice requires 2 to 9 options".to_string());
                }
                AgentRequest::try_from(AgentPayload(&AgentRequestUserChoice {
                    anchor,
                    question,
                    options,
                }))
            });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn set_title(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &SetSessionTitleTool),
        Added<SetSessionTitleTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str())
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
                let title = vmux_session::AgentConversationTitle::from_prompt(&args.title)
                    .map(|title| title.0)
                    .ok_or("set_session_title.title is empty")?;
                AgentRequest::try_from(AgentPayload(&AgentSetSessionTitle { anchor, title }))
            });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn start(
    mut commands: Commands,
    requests: Populated<(Entity, &StartSessionTool), AddedTool<StartSessionTool>>,
) {
    for (entity, args) in &requests {
        let prompt = args.prompt.trim();
        let agent = args.agent.trim();
        let command = if prompt.is_empty() {
            Err("start_session.prompt is empty".to_string())
        } else if agent.is_empty() {
            Err("start_session.agent is empty".to_string())
        } else {
            let cwd = args
                .cwd
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            AgentRequest::try_from(AgentPayload(&AgentStartSession {
                prompt: prompt.to_string(),
                agent: agent.to_string(),
                cwd,
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn compare(
    mut commands: Commands,
    requests: Populated<(Entity, &CompareSessionsTool), AddedTool<CompareSessionsTool>>,
) {
    for (entity, args) in &requests {
        let command =
            ComparePlan::build(&args.prompt, &args.agents, args.cwd.as_deref()).and_then(|plan| {
                AgentRequest::try_from(AgentPayload(&AgentCompareSessions {
                    prompt: plan.prompt,
                    agents: plan.agents,
                    cwd: args.cwd.clone(),
                }))
            });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn status(
    mut commands: Commands,
    requests: Populated<(Entity, &SessionStatusTool), AddedTool<SessionStatusTool>>,
) {
    for (entity, args) in &requests {
        let sid = args.sid.trim();
        let query = if sid.is_empty() {
            Err("session_status.sid is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSessionStatus {
                sid: sid.to_string(),
            }))
        };
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn approve(
    mut commands: Commands,
    requests: Populated<(Entity, &SessionApproveTool), AddedTool<SessionApproveTool>>,
) {
    for (entity, args) in &requests {
        let sid = args.sid.trim();
        let command = if sid.is_empty() {
            Err("session_approve.sid is empty".to_string())
        } else {
            let decision = match args.decision.trim() {
                "allow" => Ok(ApprovalDecision::Allow),
                "allow_always" => Ok(ApprovalDecision::AllowAlways),
                "deny" => Ok(ApprovalDecision::Deny),
                other => Err(format!("invalid session_approve.decision '{other}'")),
            };
            decision.and_then(|decision| {
                AgentRequest::try_from(AgentPayload(&AgentSessionApprove {
                    sid: sid.to_string(),
                    call_id: args
                        .call_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned),
                    decision,
                }))
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn route_queries(
    mut queries: PopulatedMessageReader<ToolQueryRequest>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Option<&AgentId>,
            Option<&RunState>,
            Option<&RunApproval>,
            Option<&RunError>,
        ),
        With<Session>,
    >,
    transcripts: Transcripts,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id != AgentSessionStatus::ID {
            continue;
        }
        handled.write(ToolQueryHandled(request.request_id));
        let result = match serde_json::from_slice::<AgentSessionStatus>(&request.query.body) {
            Ok(query) => {
                let found = sessions.iter().find(|(_, id, ..)| id.0 == query.sid);
                match found {
                    Some((entity, id, agent, state, approval, error)) => {
                        let history = transcripts.get(entity);
                        let mut assistant_messages = 0usize;
                        let mut tool_call_count = 0usize;
                        for message in &history.messages {
                            if let Message::Assistant { blocks } = message {
                                assistant_messages += 1;
                                for block in blocks {
                                    if matches!(block, AssistantBlock::ToolUse { .. }) {
                                        tool_call_count += 1;
                                    }
                                }
                            }
                        }
                        let state_label = match state.copied().unwrap_or_default() {
                            RunState::Idle => "idle",
                            RunState::Streaming => "running",
                            RunState::AwaitingApproval => "awaiting_approval",
                            RunState::Errored => "error",
                        };
                        Ok(json!({
                            "sid": id.0,
                            "agent": agent.map(|value| value.0.as_str()).unwrap_or(""),
                            "state": state_label,
                            "message_count": history.messages.len(),
                            "assistant_messages": assistant_messages,
                            "tool_call_count": tool_call_count,
                            "approval_tool": approval.map(|item| item.name.as_str()),
                            "approval_call_id": approval.map(|item| item.call_id.as_str()),
                            "error": error.map(|item| item.0.as_str()),
                        })
                        .to_string())
                    }
                    None => Err(format!("session '{}' not found", query.sid)),
                }
            }
            Err(error) => Err(error.to_string()),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
        )));
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::protocol::{
        AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
    };
    use vmux_api::session::{AssistantBlock, Message};
    use vmux_ecs::service::ServiceRequest;
    use vmux_ecs::time::TimePlugin;
    use vmux_session::{
        AgentId, RunApproval, RunError, RunState, Session, SessionId, SnapshotReceived,
    };
    use vmux_tool::{ToolQueryHandled, ToolQueryRequest};

    use super::*;

    #[test]
    fn session_status_query_reports_canonical_state_and_transcript_counts() {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            crate::DomainPlugin,
            ChatToolPlugin,
        ));
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId::new("sess-1"),
                AgentId("codex".into()),
                RunState::AwaitingApproval,
                RunApproval {
                    call_id: "call-1".into(),
                    name: "browser_navigate".into(),
                    args: serde_json::json!({}),
                },
            ))
            .id();
        app.world_mut().write_message(SnapshotReceived {
            session: SessionId::new("sess-1"),
            messages: vec![
                Message::user("hello"),
                Message::Assistant {
                    blocks: vec![
                        AssistantBlock::Text("checking".into()),
                        AssistantBlock::ToolUse {
                            call_id: "call-1".into(),
                            name: "browser_navigate".into(),
                            args: "{}".into(),
                            kind: None,
                            parent_call_id: None,
                        },
                    ],
                },
            ],
        });
        app.update();
        let request_id = AgentRequestId([42; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id,
            query: AgentRequest::try_from(AgentPayload(&AgentSessionStatus {
                sid: "sess-1".into(),
            }))
            .unwrap(),
        });
        app.update();

        let handled: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ToolQueryHandled>>()
            .drain()
            .collect();
        assert_eq!(handled.len(), 1);
        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 1);
        let ClientMessage::AgentQueryResult(AgentQueryResult {
            content, is_error, ..
        }) = &responses[0].0
        else {
            panic!("expected AgentQueryResult");
        };
        assert!(!is_error);
        let payload: serde_json::Value = serde_json::from_str(content).unwrap();
        assert_eq!(payload["sid"], "sess-1");
        assert_eq!(payload["agent"], "codex");
        assert_eq!(payload["state"], "awaiting_approval");
        assert_eq!(payload["message_count"], 2);
        assert_eq!(payload["assistant_messages"], 1);
        assert_eq!(payload["tool_call_count"], 1);
        assert_eq!(payload["approval_tool"], "browser_navigate");
        assert_eq!(payload["approval_call_id"], "call-1");

        app.world_mut()
            .entity_mut(session)
            .insert((RunState::Errored, RunError("boom".into())));
        app.world_mut().write_message(ToolQueryRequest {
            request_id: AgentRequestId([43; 16]),
            query: AgentRequest::try_from(AgentPayload(&AgentSessionStatus {
                sid: "sess-1".into(),
            }))
            .unwrap(),
        });
        app.update();
        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        let ClientMessage::AgentQueryResult(AgentQueryResult {
            content, is_error, ..
        }) = &responses[0].0
        else {
            panic!("expected AgentQueryResult");
        };
        assert!(!is_error);
        let payload: serde_json::Value = serde_json::from_str(content).unwrap();
        assert_eq!(payload["state"], "error");
        assert_eq!(payload["error"], "boom");
    }
}
