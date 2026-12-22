use std::path::PathBuf;

use bevy_ecs::prelude::Bundle;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{AgentAttachment, ApprovalDecision};
use vmux_api::session::RemoteSession;
use vmux_ecs::ProcessId;
use vmux_process::ProcessRuntime;

use super::{
    AcpSessionRuntime, AcpSessionWake, AcpSessions, AcpWake, ApproveAcpTool, CancelAcpSession,
    CloseAcpSession, FindAcpSession, ListAcpSessions, SendAcpPrompt, SetAcpConfig, SpawnAcpSession,
};
use crate::acp::transport::AcpMcpServers;

impl AcpSessions {
    pub fn new(runtime: Handle, wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let waker = AcpWake::waker(wake);
        let (sessions, receivers) = Self::open_with_waker(waker.clone());
        (
            sessions,
            (AcpSessionRuntime(runtime), AcpSessionWake(waker), receivers),
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn spawn(
        &self,
        sid: String,
        agent_id: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: PathBuf,
        anchor: ProcessId,
        processes: ProcessRuntime,
        mcp_command: Option<String>,
        mcp_args: Vec<String>,
        resume: Option<String>,
    ) -> Result<(), String> {
        self.spawn_with_mcp(
            sid,
            agent_id,
            command,
            args,
            env,
            cwd,
            anchor,
            processes,
            mcp_command,
            mcp_args,
            Vec::new(),
            resume,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn spawn_with_mcp(
        &self,
        sid: String,
        agent_id: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: PathBuf,
        anchor: ProcessId,
        processes: ProcessRuntime,
        mcp_command: Option<String>,
        mcp_args: Vec<String>,
        managed_mcp_servers: Vec<vmux_api::protocol::ManagedMcpServer>,
        resume: Option<String>,
    ) -> Result<(), String> {
        let mcp_servers =
            AcpMcpServers::from_sources(mcp_command, mcp_args, managed_mcp_servers, cwd.clone());
        let (response, receiver) = oneshot::channel();
        self.spawns
            .send(SpawnAcpSession {
                sid,
                agent_id,
                command,
                args,
                env,
                cwd,
                anchor,
                processes,
                mcp_servers,
                resume,
                response: Some(response),
            })
            .map_err(|_| "ACP session runtime unavailable".to_string())?;
        receiver
            .await
            .map_err(|_| "ACP session spawn was cancelled".to_string())
    }

    pub async fn send_prompt(
        &self,
        sid: String,
        text: String,
        context: Option<String>,
        attachments: Vec<AgentAttachment>,
        preferred_mode: Option<String>,
    ) -> bool {
        let (response, receiver) = oneshot::channel();
        let request = SendAcpPrompt {
            sid,
            text,
            context,
            attachments,
            preferred_mode,
            response: Some(response),
        };
        self.prompts.send(request).is_ok() && receiver.await.unwrap_or(false)
    }

    pub async fn approve(&self, sid: String, call_id: String, decision: ApprovalDecision) -> bool {
        let (response, receiver) = oneshot::channel();
        let request = ApproveAcpTool {
            sid,
            call_id,
            decision,
            response: Some(response),
        };
        self.approvals.send(request).is_ok() && receiver.await.unwrap_or(false)
    }

    pub async fn set_config(
        &self,
        sid: String,
        request_id: u64,
        config_id: Option<String>,
        value: String,
    ) -> bool {
        let (response, receiver) = oneshot::channel();
        let request = SetAcpConfig {
            sid,
            request_id,
            config_id,
            value,
            response: Some(response),
        };
        self.configs.send(request).is_ok() && receiver.await.unwrap_or(false)
    }

    pub async fn cancel(&self, sid: String) -> bool {
        let (response, receiver) = oneshot::channel();
        let request = CancelAcpSession {
            sid,
            response: Some(response),
        };
        self.cancels.send(request).is_ok() && receiver.await.unwrap_or(false)
    }

    pub async fn remote_sessions(&self) -> Vec<RemoteSession> {
        let (response, receiver) = oneshot::channel();
        let request = ListAcpSessions {
            response: Some(response),
        };
        if self.lists.send(request).is_err() {
            return Vec::new();
        }
        receiver.await.unwrap_or_default()
    }

    pub async fn remote_session(&self, sid: String) -> Option<RemoteSession> {
        let (response, receiver) = oneshot::channel();
        let request = FindAcpSession {
            sid,
            response: Some(response),
        };
        self.lookups.send(request).ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn close(&self, sid: String) -> bool {
        let (response, receiver) = oneshot::channel();
        let request = CloseAcpSession {
            sid,
            response: Some(response),
        };
        self.closes.send(request).is_ok() && receiver.await.unwrap_or(false)
    }
}
