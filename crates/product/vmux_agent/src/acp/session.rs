use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::oneshot;
use vmux_api::protocol::{AcpSpawnWithMcp, AgentAttachment, ApprovalDecision};
use vmux_api::session::RemoteSession;
use vmux_process::Runtime as ProcessRuntime;

use super::{
    AcpSessions, ApproveAcpTool, CancelAcpSession, CloseAcpSession, FindAcpSession, SendAcpPrompt,
    SetAcpConfig, SpawnAcpSession,
};
use crate::acp::transport::AcpMcpServers;

pub(crate) struct AcpSpawnSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) spawn: AcpSpawnWithMcp,
    pub(crate) processes: ProcessRuntime,
}

impl IntoFuture for AcpSpawnSession {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let spawn = self.spawn;
            let mcp_servers = AcpMcpServers::from((
                spawn.mcp_command,
                spawn.mcp_args,
                spawn.managed_mcp_servers,
                PathBuf::from(&spawn.cwd),
            ));
            let (response, receiver) = oneshot::channel();
            let sent = self.sessions.spawns.send(SpawnAcpSession {
                sid: spawn.sid,
                agent_id: spawn.agent_id,
                command: spawn.command,
                args: spawn.args,
                env: spawn.env,
                cwd: PathBuf::from(spawn.cwd),
                anchor: spawn.anchor,
                processes: self.processes,
                mcp_servers,
                resume: spawn.resume_acp_session_id,
                response: Some(response),
            });
            sent.map_err(|_| "ACP session runtime unavailable".to_string())?;
            receiver
                .await
                .map_err(|_| "ACP session spawn was cancelled".to_string())
        })
    }
}

pub(crate) struct AcpSendPrompt {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
    pub(crate) text: String,
    pub(crate) context: Option<String>,
    pub(crate) attachments: Vec<AgentAttachment>,
    pub(crate) preferred_mode: Option<String>,
}

impl IntoFuture for AcpSendPrompt {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = SendAcpPrompt {
                sid: self.sid,
                text: self.text,
                context: self.context,
                attachments: self.attachments,
                preferred_mode: self.preferred_mode,
                response: Some(response),
            };
            self.sessions.prompts.send(request).is_ok() && receiver.await.unwrap_or(false)
        })
    }
}

pub(crate) struct AcpApproveTool {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
    pub(crate) call_id: String,
    pub(crate) decision: ApprovalDecision,
}

impl IntoFuture for AcpApproveTool {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = ApproveAcpTool {
                sid: self.sid,
                call_id: self.call_id,
                decision: self.decision,
                response: Some(response),
            };
            self.sessions.approvals.send(request).is_ok() && receiver.await.unwrap_or(false)
        })
    }
}

pub(crate) struct AcpSetConfig {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
    pub(crate) request_id: u64,
    pub(crate) config_id: Option<String>,
    pub(crate) value: String,
}

impl IntoFuture for AcpSetConfig {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = SetAcpConfig {
                sid: self.sid,
                request_id: self.request_id,
                config_id: self.config_id,
                value: self.value,
                response: Some(response),
            };
            self.sessions.configs.send(request).is_ok() && receiver.await.unwrap_or(false)
        })
    }
}

pub(crate) struct AcpCancelSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

impl IntoFuture for AcpCancelSession {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = CancelAcpSession {
                sid: self.sid,
                response: Some(response),
            };
            self.sessions.cancels.send(request).is_ok() && receiver.await.unwrap_or(false)
        })
    }
}

pub(crate) struct AcpRemoteSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

impl IntoFuture for AcpRemoteSession {
    type Output = Option<RemoteSession>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = FindAcpSession {
                sid: self.sid,
                response: Some(response),
            };
            self.sessions.lookups.send(request).ok()?;
            receiver.await.ok().flatten()
        })
    }
}

pub(crate) struct AcpCloseSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

impl IntoFuture for AcpCloseSession {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            let request = CloseAcpSession {
                sid: self.sid,
                response: Some(response),
            };
            self.sessions.closes.send(request).is_ok() && receiver.await.unwrap_or(false)
        })
    }
}
