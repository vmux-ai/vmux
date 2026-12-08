use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::UiInput;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::json;
use vmux_api::ProcessId;
use vmux_api::protocol::{
    AgentCommandResult, AgentPromptEnvelope, ApprovalDecision, ClientMessage, SharedMessage,
};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentContinuationRequest, AgentRequestAppExt, AgentRequestMessage,
    AgentRequestRouteSet, AgentSessionRoot, CommandOrigin,
};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{Description, EntityTarget, PageOpenTarget};
use vmux_session::{AgentId, Route, RunApproval, RunState, Session, SessionId};

use super::projections::{ChatSynced, SessionView};
use super::start::StartRequest;

#[vmux_api::agent]
pub(crate) struct AgentRequestUserChoice {
    pub anchor: ProcessId,
    pub question: String,
    pub options: Vec<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentSetSessionTitle {
    pub anchor: ProcessId,
    pub title: String,
}

#[vmux_api::agent]
pub(crate) struct AgentStartSession {
    pub prompt: String,
    pub agent: String,
    pub cwd: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentSessionStatus {
    pub sid: String,
}

#[vmux_api::agent]
pub(crate) struct AgentSessionApprove {
    pub sid: String,
    pub call_id: Option<String>,
    pub decision: ApprovalDecision,
}

pub(super) struct AgentProjectionPlugin;

impl Plugin for AgentProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_agent_request::<AgentRequestUserChoice>()
            .add_agent_request::<AgentSetSessionTitle>()
            .add_agent_request::<AgentStartSession>()
            .add_agent_request::<AgentSessionApprove>()
            .add_message::<AgentContinuationRequest>()
            .add_message::<ServiceRequest>()
            .add_message::<StartRequest>()
            .add_observer(resume_choice)
            .add_systems(
                Update,
                (
                    request_user_choice.after(AgentRequestRouteSet),
                    set_title.after(AgentRequestRouteSet),
                    start.after(AgentRequestRouteSet),
                    approve.after(AgentRequestRouteSet),
                    finalize_conversation_title,
                ),
            );
    }
}

pub const USER_CHOICE_REQUESTED: &str = "User choice requested. Stop this turn and wait. vmux will resume this same conversation with the selected option.";

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingAgentChoice {
    pub session_entity: Entity,
    pub question: String,
    pub options: Vec<String>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResumeAgentChoice;

#[derive(SystemParam)]
struct AgentChatTarget<'w, 's> {
    anchors: Query<'w, 's, (Entity, &'static ProcessId)>,
    child_of: Query<'w, 's, &'static ChildOf>,
    targets: Query<'w, 's, &'static EntityTarget<Session>>,
    session_roots: Query<'w, 's, (), With<AgentSessionRoot>>,
}

impl AgentChatTarget<'_, '_> {
    fn resolve(&self, anchor: ProcessId) -> Option<(Entity, Entity)> {
        let agent = self
            .anchors
            .iter()
            .find_map(|(entity, process_id)| (*process_id == anchor).then_some(entity))?;
        let stack = self.child_of.get(agent).ok()?.parent();
        let session = self.targets.get(stack).ok()?.entity();
        self.session_roots
            .contains(session)
            .then_some((agent, session))
    }
}

fn start(
    mut requests: MessageReader<AgentRequestMessage<AgentStartSession>>,
    mut starts: MessageWriter<StartRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let prompt = request.payload.prompt.trim();
        let agent = request.payload.agent.trim();
        let result = if prompt.is_empty() {
            AgentCommandResult::Error("start_session.prompt is empty".to_string())
        } else if agent.is_empty() {
            AgentCommandResult::Error("start_session.agent is empty".to_string())
        } else {
            let explicit_cwd = request
                .payload
                .cwd
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            if explicit_cwd.as_ref().is_some_and(|cwd| !cwd.is_absolute()) {
                responses.write(request.reply.response(AgentCommandResult::Error(
                    "start_session.cwd must be an absolute path".to_string(),
                )));
                continue;
            }
            let cwd = explicit_cwd
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                })
                .or_else(|| std::env::current_dir().ok().filter(|p| p.is_absolute()))
                .unwrap_or_else(std::env::temp_dir);
            let start = StartRequest::from_prompt(
                prompt,
                cwd,
                AgentId(agent.to_string()),
                PageOpenTarget::NewStack,
                Vec::new(),
            );
            let id = start.id().clone();
            let url = Route::Session(id.clone()).url();
            starts.write(start);
            AgentCommandResult::Text(
                json!({
                    "sid": id.0,
                    "agent": agent,
                    "url": url,
                })
                .to_string(),
            )
        };
        responses.write(request.reply.response(result));
    }
}

fn approve(
    mut requests: MessageReader<AgentRequestMessage<AgentSessionApprove>>,
    mut sessions: Query<(Entity, &SessionId, &mut RunState, Option<&RunApproval>), With<Session>>,
    mut service: MessageWriter<ServiceRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if matches!(
            request.origin,
            CommandOrigin::Agent { sid: Some(_), .. }
                | CommandOrigin::Agent {
                    anchor: Some(_),
                    ..
                }
        ) {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "session_approve cannot be called by an agent session".to_string(),
            )));
            continue;
        }
        let sid = request.payload.sid.trim();
        let result = match sessions.iter_mut().find(|(_, id, ..)| id.0 == sid) {
            None => AgentCommandResult::Error(format!("session '{sid}' not found")),
            Some((_, _, state, _)) if !matches!(*state, RunState::AwaitingApproval) => {
                AgentCommandResult::Error(format!("session '{sid}' is not awaiting approval"))
            }
            Some((_, _, _, None)) => {
                AgentCommandResult::Error(format!("session '{sid}' has no pending approval"))
            }
            Some((entity, id, mut state, Some(approval))) => {
                let expected = request
                    .payload
                    .call_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if expected.is_some_and(|call_id| call_id != approval.call_id) {
                    AgentCommandResult::Error(format!(
                        "pending approval call_id '{}' mismatch",
                        approval.call_id
                    ))
                } else {
                    let (call_id, tool) = (approval.call_id.clone(), approval.name.clone());
                    service.write(ServiceRequest(ClientMessage::Shared(
                        SharedMessage::AgentApprove {
                            sid: id.0.clone(),
                            call_id: call_id.clone(),
                            decision: request.payload.decision,
                        },
                    )));
                    *state = RunState::Streaming;
                    commands.entity(entity).remove::<RunApproval>();
                    AgentCommandResult::Text(
                        json!({ "sid": id.0, "call_id": call_id, "tool": tool }).to_string(),
                    )
                }
            }
        };
        responses.write(request.reply.response(result));
    }
}

fn request_user_choice(
    mut requests: MessageReader<AgentRequestMessage<AgentRequestUserChoice>>,
    targets: AgentChatTarget,
    choices: Query<(), With<PendingAgentChoice>>,
    views: Query<(), With<SessionView>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let result = match targets.resolve(request.payload.anchor) {
            None => AgentCommandResult::Error("agent pane not found".to_string()),
            Some((agent, _)) if choices.contains(agent) => {
                AgentCommandResult::Text(USER_CHOICE_REQUESTED.to_string())
            }
            Some((agent, session)) if views.contains(agent) => {
                commands
                    .entity(agent)
                    .insert((
                        PendingAgentChoice {
                            session_entity: session,
                            question: request.payload.question.clone(),
                            options: request.payload.options.clone(),
                        },
                        ResumeAgentChoice,
                    ))
                    .remove::<ChatSynced>();
                AgentCommandResult::Text(USER_CHOICE_REQUESTED.to_string())
            }
            Some(_) => AgentCommandResult::Error(
                "Native choice prompts require the chat agent view; ask the user with the same numbered options in the current terminal session."
                    .to_string(),
            ),
        };
        responses.write(request.reply.response(result));
    }
}

fn set_title(
    mut requests: MessageReader<AgentRequestMessage<AgentSetSessionTitle>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    targets: AgentChatTarget,
    sessions: Query<&SessionId, With<Session>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let result = match targets.resolve(request.payload.anchor) {
            Some((_, session)) => match sessions.get(session) {
                Ok(session_id) => {
                    let Some(title) =
                        vmux_session::AgentConversationTitle::from_prompt(&request.payload.title)
                    else {
                        responses.write(request.reply.response(AgentCommandResult::Error(
                            "set_session_title.title is empty".to_string(),
                        )));
                        continue;
                    };
                    commands.queue(crate::mutation::Request::local(
                        session_id.clone(),
                        crate::mutation::Mutation::rename(title.0),
                    ));
                    AgentCommandResult::Ok
                }
                Err(_) => {
                    AgentCommandResult::Error("set_session_title session was not found".to_string())
                }
            },
            None => AgentCommandResult::Error(
                "set_session_title requires an active agent conversation".to_string(),
            ),
        };
        responses.write(request.reply.response(result));
    }
}

fn finalize_conversation_title(
    sessions: Query<
        (
            Entity,
            &SessionId,
            &RunState,
            Has<vmux_session::TitlePending>,
            Option<&Description>,
        ),
        (With<Session>, Changed<RunState>),
    >,
    transcripts: vmux_session::Transcripts,
    mut commands: Commands,
) {
    for (entity, session_id, run_state, title_pending, description) in &sessions {
        if !matches!(run_state, RunState::Idle) {
            continue;
        }
        let needs_description = description.is_none_or(|value| value.0.trim().is_empty());
        if !title_pending && !needs_description {
            continue;
        }
        let history = transcripts.get(entity);
        let mut first_user = None;
        let mut first_assistant = None;
        for message in &history.messages {
            match message {
                vmux_api::session::Message::User { text, .. } if first_user.is_none() => {
                    first_user = ConversationTitle::unwrap_user_text(text);
                }
                vmux_api::session::Message::Assistant { blocks } if first_assistant.is_none() => {
                    for block in blocks {
                        if let vmux_api::session::AssistantBlock::Text(text) = block
                            && !text.trim().is_empty()
                        {
                            first_assistant = Some(text.as_str());
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        let (Some(user_prompt), Some(assistant_reply)) = (first_user, first_assistant) else {
            continue;
        };
        let Some(prompt_line) = ConversationTitle(user_prompt).first_prose_line() else {
            continue;
        };
        let summary_source = ConversationTitle(assistant_reply)
            .first_prose_line()
            .unwrap_or_else(|| prompt_line.clone());
        let summary = ConversationTitle(ConversationTitle(&summary_source).first_sentence().trim())
            .truncate_words(240);
        if summary.is_empty() {
            continue;
        }
        if !title_pending {
            commands.queue(crate::mutation::Request::local(
                session_id.clone(),
                crate::mutation::Mutation::describe(summary),
            ));
            continue;
        }
        let mut raw_title = prompt_line.as_str();
        let lower = raw_title.to_ascii_lowercase();
        for prefix in [
            "please ",
            "can you please ",
            "could you please ",
            "can you ",
            "could you ",
            "would you ",
            "help me ",
            "i want to ",
            "i need to ",
            "i would like to ",
            "let's ",
        ] {
            if lower.starts_with(prefix) && raw_title.len() > prefix.len() {
                raw_title = raw_title[prefix.len()..].trim();
                break;
            }
        }
        let clause = ConversationTitle(
            ConversationTitle(raw_title)
                .first_sentence()
                .trim_end_matches(['.', '!', '?', ':', ';', ',']),
        )
        .strip_trailing_parenthetical();
        if clause.is_empty() {
            continue;
        }
        let truncated_title = ConversationTitle(clause).truncate_words(44);
        let mut chars = truncated_title.chars();
        let Some(first) = chars.next() else {
            continue;
        };
        let title = format!("{}{}", first.to_uppercase(), chars.as_str());
        commands.queue(crate::mutation::Request::local(
            session_id.clone(),
            crate::mutation::Mutation::summarize(title, summary),
        ));
    }
}

#[derive(Clone, Copy)]
struct ConversationTitle<'a>(&'a str);

impl<'a> ConversationTitle<'a> {
    fn unwrap_user_text(raw: &'a str) -> Option<&'a str> {
        let envelope = AgentPromptEnvelope::new(raw);
        if let Some(display) = envelope.display() {
            let trimmed = display.trim();
            return (!trimmed.is_empty()).then_some(trimmed);
        }
        if envelope.has_private_context() {
            return None;
        }
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then_some(trimmed)
    }

    fn first_prose_line(self) -> Option<String> {
        let mut in_fence = false;
        for raw_line in self.0.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence || trimmed.is_empty() {
                continue;
            }
            let stripped = trimmed
                .trim_start_matches(['#', '>', '-', '*', ' '])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !stripped.is_empty() {
                return Some(stripped);
            }
        }
        None
    }

    fn first_sentence(self) -> &'a str {
        for (index, ch) in self.0.char_indices() {
            if matches!(ch, '.' | '!' | '?') {
                let next = index + ch.len_utf8();
                if self.0.len() == next || self.0[next..].starts_with(char::is_whitespace) {
                    return &self.0[..next];
                }
            }
        }
        self.0
    }

    fn strip_trailing_parenthetical(self) -> &'a str {
        let trimmed = self.0.trim();
        if trimmed.ends_with(')')
            && let Some(open) = trimmed.rfind('(')
            && open > 0
        {
            let prefix = trimmed[..open].trim_end();
            if !prefix.is_empty() {
                return prefix;
            }
        }
        trimmed
    }

    fn truncate_words(self, max_chars: usize) -> String {
        if self.0.chars().count() <= max_chars {
            return self.0.to_string();
        }
        let budget = max_chars.saturating_sub(1);
        let mut result = String::new();
        for word in self.0.split_whitespace() {
            let candidate_len = if result.is_empty() {
                word.chars().count()
            } else {
                result.chars().count() + 1 + word.chars().count()
            };
            if candidate_len > budget {
                break;
            }
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(word);
        }
        if result.is_empty() {
            result = self.0.chars().take(budget).collect();
        }
        result.push('…');
        result
    }
}

fn resume_choice(
    trigger: On<UiInput<crate::event::ChatChoiceSelected>>,
    choices: Query<&PendingAgentChoice, With<ResumeAgentChoice>>,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(choice) = choices.get(event.webview) else {
        return;
    };
    let Some(selected) = choice.options.get(event.payload.index as usize) else {
        return;
    };
    continuations.write(AgentContinuationRequest {
        session: choice.session_entity,
        context: format!(
            "VMUX USER CHOICE: For \"{}\", the user selected \"{}\". Continue the original request in this same conversation.",
            choice.question, selected
        ),
    });
    commands
        .entity(event.webview)
        .remove::<(PendingAgentChoice, ResumeAgentChoice)>()
        .remove::<ChatSynced>();
}
