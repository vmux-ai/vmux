use std::path::PathBuf;

use bevy_ecs::prelude::Bundle;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{AgentAttachment, ApprovalDecision};
use vmux_api::session::RemoteSession;
use vmux_process::Runtime as ProcessRuntime;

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
    pub async fn spawn_with_mcp(
        &self,
        spawn: vmux_api::protocol::AcpSpawnWithMcp,
        processes: ProcessRuntime,
    ) -> Result<(), String> {
        let cwd = PathBuf::from(spawn.cwd);
        let mcp_servers = AcpMcpServers::from_sources(
            spawn.mcp_command,
            spawn.mcp_args,
            spawn.managed_mcp_servers,
            cwd.clone(),
        );
        let (response, receiver) = oneshot::channel();
        self.spawns
            .send(SpawnAcpSession {
                sid: spawn.sid,
                agent_id: spawn.agent_id,
                command: spawn.command,
                args: spawn.args,
                env: spawn.env,
                cwd,
                anchor: spawn.anchor,
                processes,
                mcp_servers,
                resume: spawn.resume_acp_session_id,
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
