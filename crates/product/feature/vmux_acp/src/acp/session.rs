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
use crate::driver::acp::AcpMcpServers;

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
        vmux_ecs::channel::SpawnSenderOps(&self.spawns)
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
        if vmux_ecs::channel::SpawnSenderOps(&self.prompts)
            .send(SendAcpPrompt {
                sid,
                text,
                context,
                attachments,
                preferred_mode,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub async fn approve(&self, sid: String, call_id: String, decision: ApprovalDecision) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.approvals)
            .send(ApproveAcpTool {
                sid,
                call_id,
                decision,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub async fn set_config(
        &self,
        sid: String,
        request_id: u64,
        config_id: Option<String>,
        value: String,
    ) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.configs)
            .send(SetAcpConfig {
                sid,
                request_id,
                config_id,
                value,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub async fn cancel(&self, sid: String) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.cancels)
            .send(CancelAcpSession {
                sid,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub async fn remote_sessions(&self) -> Vec<RemoteSession> {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.lists)
            .send(ListAcpSessions {
                response: Some(response),
            })
            .is_err()
        {
            return Vec::new();
        }
        receiver.await.unwrap_or_default()
    }

    pub async fn remote_session(&self, sid: String) -> Option<RemoteSession> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.lookups)
            .send(FindAcpSession {
                sid,
                response: Some(response),
            })
            .ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn close(&self, sid: String) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.closes)
            .send(CloseAcpSession {
                sid,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }
}
