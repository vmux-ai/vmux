use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_api::session::Message as SessionMessage;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AgentPromptContribution(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AgentDisabledSkillRoot(pub PathBuf);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentSessionRoot;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AgentContinuationRequest {
    pub session: Entity,
    pub context: String,
}

#[derive(Clone, Debug, Default)]
pub enum CommandOrigin {
    #[default]
    User,
    Agent {
        sid: Option<String>,
        anchor: Option<vmux_api::ProcessId>,
    },
}

#[derive(Clone, Message)]
pub struct AgentCommandResponse {
    pub request_id: AgentRequestId,
    pub result: AgentCommandResult,
}

#[derive(Clone, Copy)]
pub struct AgentReply {
    pub request_id: AgentRequestId,
}

impl From<AgentRequestId> for AgentReply {
    fn from(request_id: AgentRequestId) -> Self {
        Self { request_id }
    }
}

impl From<AgentReply> for AgentCommandResponse {
    fn from(reply: AgentReply) -> Self {
        Self {
            request_id: reply.request_id,
            result: AgentCommandResult::Ok,
        }
    }
}

impl From<(AgentReply, AgentCommandResult)> for AgentCommandResponse {
    fn from((reply, result): (AgentReply, AgentCommandResult)) -> Self {
        Self {
            request_id: reply.request_id,
            result,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServerConfig {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct StackSessionHandoff {
    pub source_agent: String,
    pub source_sid: String,
    pub messages: Vec<SessionMessage>,
    pub context: String,
    pub truncated: bool,
}

#[derive(Message, Debug, Clone)]
pub struct SwapStackSession {
    pub stack: Entity,
    pub target_agent: String,
    pub cwd: PathBuf,
    pub handoff: Option<StackSessionHandoff>,
}
