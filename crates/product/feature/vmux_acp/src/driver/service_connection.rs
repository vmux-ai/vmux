use std::collections::HashMap;
use std::path::PathBuf;

use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
    ServiceMessage, SharedMessage,
};
use vmux_transport::service::{RemoteFuture, ServiceProtocolConnection};

use super::catalog::{CatalogDriver, CatalogRequest};
use super::service::{AcpService, AcpServiceOps};
use crate::service::AgentContent;

pub(super) struct AcpServiceConnection {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    command_subscription: Option<JoinHandle<()>>,
    session_forwarders: HashMap<String, JoinHandle<()>>,
    catalog_tasks: HashMap<u64, JoinHandle<()>>,
}

struct AcpServiceConnectionMut<'a>(&'a mut AcpServiceConnection);

impl AcpServiceConnection {
    pub(super) fn new(
        service: AcpService,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Self {
        Self {
            service,
            outbound,
            command_subscription: None,
            session_forwarders: HashMap::new(),
            catalog_tasks: HashMap::new(),
        }
    }

    fn forward_agent_request(
        &self,
        request_id: AgentRequestId,
        anchor: Option<vmux_ecs::ProcessId>,
        request: AgentRequest,
    ) {
        let broker = self.service.broker.clone();
        let outbound = self.outbound.clone();
        tokio::spawn(async move {
            let message = match broker.command(request_id, anchor, request).await {
                Ok(result) => ServiceMessage::AgentCommandResult { request_id, result },
                Err(message) => ServiceMessage::Error { message },
            };
            let _ = outbound.send(message);
        });
    }

    fn forward_agent_query(&self, request_id: AgentRequestId, query: AgentRequest) {
        let service = self.service.clone();
        let broker = self.service.broker.clone();
        let outbound = self.outbound.clone();
        tokio::spawn(async move {
            let message = match AcpServiceOps(&service)
                .process_response(request_id, &query)
                .await
            {
                Ok(Some(message)) => message,
                Ok(None) => match broker.query(request_id, query).await {
                    Ok(message) => message,
                    Err(message) => ServiceMessage::Error { message },
                },
                Err(message) => ServiceMessage::Error { message },
            };
            let _ = outbound.send(message);
        });
    }

    async fn resolve_query_result(&self, result: AgentQueryResult) {
        let request_id = result.request_id;
        let message = ServiceMessage::AgentQueryResult(result);
        if !self
            .service
            .broker
            .resolve_query(request_id, message.clone())
            .await
            && let Ok(content) = AgentContent::try_from(message)
        {
            self.service
                .broker
                .resolve_tool(request_id, content.content, content.is_error)
                .await;
        }
    }

    async fn resolve_command_response(
        &self,
        request_id: AgentRequestId,
        result: AgentCommandResult,
    ) {
        if !self
            .service
            .broker
            .resolve_command(request_id, result.clone())
            .await
        {
            let content = AgentContent::from(result);
            self.service
                .broker
                .resolve_tool(request_id, content.content, content.is_error)
                .await;
        }
    }

    async fn rebind_acp_workspace(&self, sid: String, cwd: String) {
        if let Err(message) = self
            .service
            .sessions
            .rebind_cwd(sid, PathBuf::from(cwd))
            .await
        {
            let _ = self.outbound.send(ServiceMessage::Error { message });
        }
    }
}

impl AcpServiceConnectionMut<'_> {
    async fn subscribe_agent_commands(self) {
        let (broker, outbound) = (&self.0.service.broker, &self.0.outbound);
        broker.subscribe_browser(outbound).await;
        for sid in self.0.session_forwarders.keys() {
            broker.attach_browser(sid, outbound).await;
        }
        if let Some(task) = self.0.command_subscription.take() {
            task.abort();
        }
        let mut messages = self.0.service.outbound.subscribe();
        let outbound = self.0.outbound.clone();
        self.0.command_subscription = Some(tokio::spawn(async move {
            loop {
                match messages.recv().await {
                    Ok(message) => {
                        if outbound.send(message).is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "agent stream lagged; frames were dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }));
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_acp_agent(
        self,
        sid: String,
        agent_id: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: String,
        anchor: vmux_ecs::ProcessId,
        mcp_command: Option<String>,
        mcp_args: Vec<String>,
        resume_acp_session_id: Option<String>,
    ) {
        if let Err(message) = self
            .0
            .service
            .sessions
            .spawn(
                sid.clone(),
                agent_id,
                command,
                args,
                env,
                PathBuf::from(cwd),
                anchor,
                self.0.service.processes.clone(),
                mcp_command,
                mcp_args,
                resume_acp_session_id,
            )
            .await
        {
            let _ = self.0.outbound.send(ServiceMessage::Error { message });
            return;
        }
        AcpServiceConnectionMut(self.0).attach(sid, false).await;
    }

    #[allow(clippy::too_many_arguments)]
    fn list_acp_sessions(
        self,
        request_id: u64,
        agent_id: String,
        agent_name: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: String,
    ) {
        if let Some(task) = self.0.catalog_tasks.remove(&request_id) {
            task.abort();
        }
        let outbound = self.0.outbound.clone();
        let task = tokio::spawn(async move {
            let result = CatalogDriver::list(CatalogRequest {
                command,
                args,
                env,
                cwd: PathBuf::from(cwd),
            })
            .await;
            let (supported, sessions, error) = match result {
                Ok(result) => (result.supported, result.sessions, None),
                Err(error) => (false, Vec::new(), Some(error)),
            };
            let _ = outbound.send(ServiceMessage::AcpSessionCatalog {
                request_id,
                agent_id,
                agent_name,
                supported,
                sessions,
                error,
            });
        });
        self.0.catalog_tasks.insert(request_id, task);
    }

    async fn dispatch_shared(self, message: SharedMessage) {
        match message {
            SharedMessage::ListSessions
            | SharedMessage::AgentNewChat { .. }
            | SharedMessage::AgentListAgents
            | SharedMessage::AgentListTeam
            | SharedMessage::AgentListModels { .. }
            | SharedMessage::AgentSelectModel { .. }
            | SharedMessage::AgentSetEffort { .. }
            | SharedMessage::AgentListMedia { .. } => {
                tracing::warn!("local socket: ignoring a remote-only request");
            }
            SharedMessage::AgentAttach { sid } => {
                AcpServiceConnectionMut(self.0).attach(sid, true).await;
            }
            SharedMessage::AgentInput {
                sid,
                text,
                context,
                attachments,
                preferred_mode,
            } => {
                let sessions = &self.0.service.sessions;
                sessions
                    .send_prompt(sid, text, context, attachments, preferred_mode)
                    .await;
            }
            SharedMessage::AgentCancel { sid } => {
                self.0.service.sessions.cancel(sid).await;
            }
            SharedMessage::AgentApprove {
                sid,
                call_id,
                decision,
            } => {
                let sessions = &self.0.service.sessions;
                sessions.approve(sid, call_id, decision).await;
            }
        }
    }

    async fn dispatch(self, message: ClientMessage) -> Result<(), ClientMessage> {
        self.0.catalog_tasks.retain(|_, task| !task.is_finished());
        match message {
            ClientMessage::SubscribeAgentCommands => {
                AcpServiceConnectionMut(self.0)
                    .subscribe_agent_commands()
                    .await;
            }
            ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            } => self.0.forward_agent_request(request_id, anchor, request),
            ClientMessage::AgentQuery { request_id, query } => {
                self.0.forward_agent_query(request_id, query);
            }
            ClientMessage::AgentQueryResult(result) => self.0.resolve_query_result(result).await,
            ClientMessage::AgentCommandResponse { request_id, result } => {
                self.0.resolve_command_response(request_id, result).await;
            }
            ClientMessage::Shared(shared) => {
                AcpServiceConnectionMut(self.0)
                    .dispatch_shared(shared)
                    .await;
            }
            ClientMessage::DetachAgentSession { sid } => {
                AcpServiceConnectionMut(self.0).detach(&sid).await;
            }
            ClientMessage::RebindAcpWorkspace { sid, cwd } => {
                self.0.rebind_acp_workspace(sid, cwd).await;
            }
            ClientMessage::AcpSetSessionConfig {
                sid,
                request_id,
                config_id,
                value,
            } => {
                let sessions = &self.0.service.sessions;
                sessions.set_config(sid, request_id, config_id, value).await;
            }
            ClientMessage::AuthenticateAcpAgent { sid, method_id } => {
                self.0.service.sessions.authenticate(sid, method_id).await;
            }
            ClientMessage::CloseAgentSession { sid } => {
                self.0.service.sessions.close(sid.clone()).await;
                AcpServiceConnectionMut(self.0).detach(&sid).await;
            }
            ClientMessage::AgentToolResult {
                request_id,
                content,
                is_error,
            } => {
                let broker = &self.0.service.broker;
                broker.resolve_tool(request_id, content, is_error).await;
            }
            ClientMessage::SpawnAcpAgent {
                sid,
                agent_id,
                command,
                args,
                env,
                cwd,
                anchor,
                mcp_command,
                mcp_args,
                resume_acp_session_id,
            } => {
                AcpServiceConnectionMut(self.0)
                    .spawn_acp_agent(
                        sid,
                        agent_id,
                        command,
                        args,
                        env,
                        cwd,
                        anchor,
                        mcp_command,
                        mcp_args,
                        resume_acp_session_id,
                    )
                    .await;
            }
            ClientMessage::ListAcpSessions { .. }
            | ClientMessage::CancelAcpSessionCatalog { .. } => {
                AcpServiceConnectionMut(self.0).dispatch_catalog(message);
            }
            other => return Err(other),
        }
        Ok(())
    }

    fn dispatch_catalog(self, message: ClientMessage) {
        match message {
            ClientMessage::ListAcpSessions {
                request_id,
                agent_id,
                agent_name,
                command,
                args,
                env,
                cwd,
            } => AcpServiceConnectionMut(self.0)
                .list_acp_sessions(request_id, agent_id, agent_name, command, args, env, cwd),
            ClientMessage::CancelAcpSessionCatalog { request_id } => {
                if let Some(task) = self.0.catalog_tasks.remove(&request_id) {
                    task.abort();
                }
            }
            _ => {}
        }
    }

    async fn attach(self, sid: String, include_status: bool) {
        let Some(mut messages) = self.0.service.sessions.subscribe(sid.clone()).await else {
            return;
        };
        let mut snapshots: Vec<ServiceMessage> = [
            self.0.service.sessions.snapshot(sid.clone()).await,
            self.0.service.sessions.agent_info(sid.clone()).await,
            self.0.service.sessions.config_state(sid.clone()).await,
        ]
        .into_iter()
        .flatten()
        .collect();
        if include_status {
            snapshots.extend(self.0.service.sessions.status(sid.clone()).await);
        }
        for message in snapshots {
            if self.0.outbound.send(message).is_err() {
                return;
            }
        }
        AcpServiceConnectionMut(&mut *self.0).detach(&sid).await;
        if self.0.command_subscription.is_some() {
            let (broker, outbound) = (&self.0.service.broker, &self.0.outbound);
            broker.attach_browser(&sid, outbound).await;
        }
        let outbound = self.0.outbound.clone();
        let task = tokio::spawn(async move {
            loop {
                match messages.recv().await {
                    Ok(message) => {
                        if outbound.send(message).is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "service stream lagged; frames were dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        self.0.session_forwarders.insert(sid, task);
    }

    async fn detach(self, sid: &str) {
        if let Some(task) = self.0.session_forwarders.remove(sid) {
            task.abort();
        }
        let (broker, outbound) = (&self.0.service.broker, &self.0.outbound);
        broker.detach_browser(sid, outbound).await;
    }
}

impl ServiceProtocolConnection for AcpServiceConnection {
    fn dispatch(&mut self, message: ClientMessage) -> RemoteFuture<'_, Result<(), ClientMessage>> {
        match message {
            ClientMessage::SpawnAcpAgentWithMcp(spawn) => Box::pin(async move {
                let s = *spawn;
                let sid = s.sid.clone();
                if let Err(message) = self
                    .service
                    .sessions
                    .spawn_with_mcp(
                        s.sid,
                        s.agent_id,
                        s.command,
                        s.args,
                        s.env,
                        PathBuf::from(s.cwd),
                        s.anchor,
                        self.service.processes.clone(),
                        s.mcp_command,
                        s.mcp_args,
                        s.managed_mcp_servers,
                        s.resume_acp_session_id,
                    )
                    .await
                {
                    let _ = self.outbound.send(ServiceMessage::Error { message });
                    return Ok(());
                }
                AcpServiceConnectionMut(self).attach(sid, false).await;
                Ok(())
            }),
            ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid,
                cwd,
            } => Box::pin(async move {
                let result = self
                    .service
                    .sessions
                    .rebind_cwd(sid.clone(), PathBuf::from(&cwd))
                    .await;
                let (cwd, error) = match result {
                    Ok(cwd) => (cwd.to_string_lossy().into_owned(), None),
                    Err(error) => (cwd, Some(error)),
                };
                let _ = self
                    .outbound
                    .send(ServiceMessage::AcpWorkspaceRebindResult {
                        request_id,
                        sid,
                        cwd,
                        error,
                    });
                Ok(())
            }),
            other => Box::pin(AcpServiceConnectionMut(self).dispatch(other)),
        }
    }
}

impl Drop for AcpServiceConnection {
    fn drop(&mut self) {
        if let Some(task) = self.command_subscription.take() {
            task.abort();
        }
        for (_, task) in self.session_forwarders.drain() {
            task.abort();
        }
        for (_, task) in self.catalog_tasks.drain() {
            task.abort();
        }
    }
}
