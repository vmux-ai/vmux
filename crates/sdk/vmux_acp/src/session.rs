use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::oneshot;
use vmux_api::protocol::{AcpSpawnWithMcp, AgentAttachment, ApprovalDecision};
use vmux_api::session::RemoteSession;
use vmux_process::Runtime as ProcessRuntime;

use super::{
    ApproveAcpTool, CancelAcpSession, CloseAcpSession, FindAcpSession, ListAcpSessions,
    SendAcpPrompt, Sessions, SetAcpConfig, SpawnAcpSession,
};
use crate::transport::AcpMcpServers;

pub struct SpawnSession {
    pub sessions: Sessions,
    pub spawn: AcpSpawnWithMcp,
    pub processes: ProcessRuntime,
}

impl IntoFuture for SpawnSession {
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

pub struct SendPrompt {
    pub sessions: Sessions,
    pub sid: String,
    pub text: String,
    pub context: Option<String>,
    pub attachments: Vec<AgentAttachment>,
    pub preferred_mode: Option<String>,
}

impl IntoFuture for SendPrompt {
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

pub struct ApproveTool {
    pub sessions: Sessions,
    pub sid: String,
    pub call_id: String,
    pub decision: ApprovalDecision,
}

impl IntoFuture for ApproveTool {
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

pub struct SetConfig {
    pub sessions: Sessions,
    pub sid: String,
    pub request_id: u64,
    pub config_id: Option<String>,
    pub value: String,
}

impl IntoFuture for SetConfig {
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

pub struct CancelSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for CancelSession {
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

pub struct ListSessions {
    pub sessions: Sessions,
}

impl IntoFuture for ListSessions {
    type Output = Vec<RemoteSession>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (response, receiver) = oneshot::channel();
            if self
                .sessions
                .lists
                .send(ListAcpSessions {
                    response: Some(response),
                })
                .is_err()
            {
                return Vec::new();
            }
            receiver.await.unwrap_or_default()
        })
    }
}

pub struct FindSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for FindSession {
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

pub struct CloseSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for CloseSession {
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
