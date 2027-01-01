use std::env;
use std::path::PathBuf;
use vmux_api::session::SessionRouteUrl;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::json;
use vmux_api::ProcessId;
use vmux_api::protocol::{
    AgentCommandResult, AgentPromptEnvelope, ApprovalDecision, ClientMessage, SharedMessage,
};
use vmux_api::session::{AssistantBlock, Message as SessionMessage};
use vmux_contract::agent::{
    AgentCommandResponse, AgentContinuationRequest, AgentRequestMessage, AgentRequestRoutePlugin,
    AgentRequestRouteSet, AgentSessionRoot, CommandOrigin,
};
pub use vmux_contract::session::surface::{PendingAgentChoice, USER_CHOICE_REQUESTED};
use vmux_ecs::{Description, EntityTarget, PageOpenTarget};
use vmux_session::{AgentId, Route, RunApproval, RunState, Session, SessionId};
use vmux_transport::ServiceRequest;

use super::projections::{ChatSynced, SessionView};
use super::start::StartRequest;
use crate::mutation::{Mutation, MutationKind, Request as MutationRequest};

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
        app.add_plugins((
            AgentRequestRoutePlugin::<AgentRequestUserChoice>::default(),
            AgentRequestRoutePlugin::<AgentSetSessionTitle>::default(),
            AgentRequestRoutePlugin::<AgentStartSession>::default(),
            AgentRequestRoutePlugin::<AgentSessionApprove>::default(),
        ))
        .add_message::<AgentContinuationRequest>()
        .add_message::<ServiceRequest>()
        .add_message::<StartRequest>()
        .add_observer(resume_choice)
        .add_observer(apply_conversation_title)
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

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct ResumeAgentChoice;

fn start(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentStartSession>>,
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
                responses.write(AgentCommandResponse::from((
                    request.reply,
                    AgentCommandResult::Error("start_session.cwd must be an absolute path".into()),
                )));
                continue;
            }
            let cwd = explicit_cwd
                .or_else(|| {
                    vmux_path::UserHome::try_from(())
                        .ok()
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                })
                .or_else(|| env::current_dir().ok().filter(|p| p.is_absolute()))
                .unwrap_or_else(env::temp_dir);
            let start = StartRequest::from((
                prompt.to_string(),
                cwd,
                AgentId(agent.to_string()),
                PageOpenTarget::NewStack,
                Vec::new(),
            ));
            let id = start.create.id.clone();
            let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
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
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn approve(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSessionApprove>>,
    mut sessions: Query<(Entity, &SessionId, &mut RunState, Option<&RunApproval>), With<Session>>,
    mut service: MessageWriter<ServiceRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let sid = request.payload.sid.trim();
        let result = match (
            &request.origin,
            sessions.iter_mut().find(|(_, id, ..)| id.0 == sid),
        ) {
            (
                CommandOrigin::Agent { sid: Some(_), .. }
                | CommandOrigin::Agent {
                    anchor: Some(_), ..
                },
                _,
            ) => AgentCommandResult::Error(
                "session_approve cannot be called by an agent session".into(),
            ),
            (_, None) => AgentCommandResult::Error(format!("session '{sid}' not found")),
            (_, Some((_, _, state, _))) if !matches!(*state, RunState::AwaitingApproval) => {
                AgentCommandResult::Error(format!("session '{sid}' is not awaiting approval"))
            }
            (_, Some((_, _, _, None))) => {
                AgentCommandResult::Error(format!("session '{sid}' has no pending approval"))
            }
            (_, Some((entity, id, mut state, Some(approval)))) => {
                let expected = request
                    .payload
                    .call_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty());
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
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn request_user_choice(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentRequestUserChoice>>,
    anchors: Query<(Entity, &ProcessId, &ChildOf)>,
    targets: Query<&EntityTarget<Session>>,
    session_roots: Query<(), With<AgentSessionRoot>>,
    views: Query<Has<PendingAgentChoice>, With<SessionView>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let resolved = anchors
            .iter()
            .find_map(|(e, pid, parent)| (*pid == request.payload.anchor).then_some((e, parent)))
            .and_then(|(agent, parent)| {
                let session = Entity::from(*targets.get(parent.parent()).ok()?);
                session_roots.contains(session).then_some((agent, session))
            });
        let result = match resolved {
            None => AgentCommandResult::Error("agent pane not found".to_string()),
            Some((agent, _)) if views.get(agent) == Ok(true) => {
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
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn set_title(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSetSessionTitle>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    anchors: Query<(&ProcessId, &ChildOf)>,
    targets: Query<&EntityTarget<Session>>,
    sessions: Query<&SessionId, (With<Session>, With<AgentSessionRoot>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let session = anchors
            .iter()
            .find_map(|(pid, parent)| (*pid == request.payload.anchor).then_some(parent))
            .and_then(|parent| Some(Entity::from(*targets.get(parent.parent()).ok()?)));
        let result = match session.and_then(|session| sessions.get(session).ok()) {
            Some(session_id) => {
                let Ok(title) =
                    vmux_session::AgentConversationTitle::try_from(request.payload.title.as_str())
                else {
                    let err = AgentCommandResult::Error("set_session_title.title is empty".into());
                    responses.write((request.reply, err).into());
                    continue;
                };
                commands.queue(MutationRequest::from((
                    session_id.clone(),
                    Mutation {
                        name: Some(title.0),
                        ..Mutation::from(MutationKind::Rename)
                    },
                )));
                AgentCommandResult::Ok
            }
            None => AgentCommandResult::Error(
                "set_session_title requires an active agent conversation".to_string(),
            ),
        };
        responses.write((request.reply, result).into());
    }
}

fn finalize_conversation_title(
    sessions: Populated<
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
                SessionMessage::User { text, .. } if first_user.is_none() => {
                    let envelope = AgentPromptEnvelope(text);
                    first_user = Option::<&str>::from(envelope)
                        .or_else(|| (!bool::from(envelope)).then_some(text.as_str()))
                        .map(str::trim)
                        .filter(|value| !value.is_empty());
                }
                SessionMessage::Assistant { blocks } if first_assistant.is_none() => {
                    for block in blocks {
                        if let AssistantBlock::Text(text) = block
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
        let mut prose_lines: [Option<String>; 2] = [None, None];
        for (slot, raw) in prose_lines.iter_mut().zip([user_prompt, assistant_reply]) {
            let mut in_fence = false;
            for raw_line in raw.lines() {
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
                    *slot = Some(stripped);
                    break;
                }
            }
        }
        let Some(prompt_line) = prose_lines[0].take() else {
            continue;
        };
        let summary_source = prose_lines[1].take().unwrap_or_else(|| prompt_line.clone());
        commands.trigger(FinalizeConversationTitle {
            session: entity,
            session_id: session_id.clone(),
            title_pending,
            prompt_line,
            summary_source,
        });
    }
}

#[derive(EntityEvent)]
struct FinalizeConversationTitle {
    #[event_target]
    session: Entity,
    session_id: SessionId,
    title_pending: bool,
    prompt_line: String,
    summary_source: String,
}

fn apply_conversation_title(trigger: On<FinalizeConversationTitle>, mut commands: Commands) {
    let event = trigger.event();
    let mut raw_title = event.prompt_line.as_str();
    let lower = raw_title.to_ascii_lowercase();
    for prefix in "please |can you please |could you please |can you |could you |would you |help me |i want to |i need to |i would like to |let's ".split('|') {
        if lower.starts_with(prefix)
            && let Some(rest) = raw_title.get(prefix.len()..)
            && !rest.is_empty()
        {
            raw_title = rest.trim();
            break;
        }
    }
    let mut sentences = [event.summary_source.as_str(), raw_title];
    for sentence in &mut sentences {
        for (index, ch) in sentence.char_indices() {
            if matches!(ch, '.' | '!' | '?')
                && let Some((head, tail)) = sentence.split_at_checked(index + ch.len_utf8())
                && (tail.is_empty() || tail.starts_with(char::is_whitespace))
            {
                *sentence = head;
                break;
            }
        }
    }
    let summary_text = sentences[0].trim();
    let trimmed_clause = sentences[1]
        .trim_end_matches(['.', '!', '?', ':', ';', ','])
        .trim();
    let clause = match trimmed_clause
        .ends_with(')')
        .then(|| trimmed_clause.rfind('('))
        .flatten()
    {
        Some(open) if open > 0 => {
            let prefix = trimmed_clause.get(..open).unwrap_or_default().trim_end();
            if prefix.is_empty() {
                trimmed_clause
            } else {
                prefix
            }
        }
        _ => trimmed_clause,
    };
    let mut truncated = [String::new(), String::new()];
    for (slot, (source, max_chars)) in truncated
        .iter_mut()
        .zip([(summary_text, 240usize), (clause, 44usize)])
    {
        if source.chars().count() <= max_chars {
            *slot = source.to_string();
            continue;
        }
        let budget = max_chars.saturating_sub(1);
        let mut result = String::new();
        for word in source.split_whitespace() {
            let next =
                result.chars().count() + usize::from(!result.is_empty()) + word.chars().count();
            if next > budget {
                break;
            }
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(word);
        }
        if result.is_empty() {
            result = source.chars().take(budget).collect();
        }
        *slot = format!("{result}…");
    }
    let [summary, truncated_title] = truncated;
    if summary.is_empty() {
        return;
    }
    if !event.title_pending {
        commands.queue(MutationRequest::from((
            event.session_id.clone(),
            Mutation {
                description: Some(summary),
                ..Mutation::from(MutationKind::Describe)
            },
        )));
        return;
    }
    let mut chars = truncated_title.chars();
    let Some(first) = chars.next() else {
        return;
    };
    let title = format!("{}{}", first.to_uppercase(), chars.as_str());
    commands.queue(MutationRequest::from((
        event.session_id.clone(),
        Mutation {
            name: Some(title),
            description: Some(summary),
            ..Mutation::from(MutationKind::Summarize)
        },
    )));
}

fn resume_choice(
    trigger: On<vmux_ecs::UiEvent<crate::event::ChatChoiceSelected>>,
    choices: Query<&PendingAgentChoice, With<ResumeAgentChoice>>,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(choice) = choices.get(event.page) else {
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
        .entity(event.page)
        .remove::<(PendingAgentChoice, ResumeAgentChoice, ChatSynced)>();
}
