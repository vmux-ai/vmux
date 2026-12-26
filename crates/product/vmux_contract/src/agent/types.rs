use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_api::protocol::{AcpSpawnWithMcp, AgentCommandResult, AgentRequestId};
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

impl CommandOrigin {
    pub fn is_agent(&self) -> bool {
        matches!(self, Self::Agent { .. })
    }

    pub fn allows_focus(&self, requested: bool) -> bool {
        requested && !self.is_agent()
    }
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

impl AgentReply {
    pub fn new(request_id: AgentRequestId) -> Self {
        Self { request_id }
    }

    pub fn response(self, result: AgentCommandResult) -> AgentCommandResponse {
        AgentCommandResponse {
            request_id: self.request_id,
            result,
        }
    }

    pub fn ok(self) -> AgentCommandResponse {
        self.response(AgentCommandResult::Ok)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServerConfig {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

impl McpServerConfig {
    pub fn apply_to_spawn(self, spawn: &mut AcpSpawnWithMcp) {
        spawn.mcp_command = Some(self.command);
        spawn.mcp_args = self.args;
    }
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
