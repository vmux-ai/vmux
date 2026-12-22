use std::path::PathBuf;

use tokio::sync::mpsc;
use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
    ServiceMessage, SharedMessage,
};
use vmux_transport::service::{RemoteFuture, ServiceProtocolConnection};

use super::AgentContent;
use super::forwarders::{CatalogTasks, SessionForwarders};
use super::runtime::{AcpService, ProcessQuery};

struct AgentForwarder {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl AgentForwarder {
    fn forward_request(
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

    fn forward_query(&self, request_id: AgentRequestId, query: AgentRequest) {
        let broker = self.service.broker.clone();
        let processes = self.service.processes.clone();
        let outbound = self.outbound.clone();
        tokio::spawn(async move {
            let process_query = ProcessQuery::new(broker.clone(), processes);
            let message = match process_query.execute(request_id, &query).await {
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

    async fn resolve_query(&self, result: AgentQueryResult) {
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

    async fn resolve_command(&self, request_id: AgentRequestId, result: AgentCommandResult) {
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

    async fn rebind_workspace(&self, sid: String, cwd: String) {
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

pub(super) struct AcpServiceConnection {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    forwarder: AgentForwarder,
    streams: SessionForwarders,
    catalog: CatalogTasks,
}

impl AcpServiceConnection {
    pub(super) fn new(
        service: AcpService,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Self {
        Self {
            forwarder: AgentForwarder {
                service: service.clone(),
                outbound: outbound.clone(),
            },
            streams: SessionForwarders::new(outbound.clone()),
            catalog: CatalogTasks::new(outbound.clone()),
            service,
            outbound,
        }
    }

    async fn dispatch_shared(&mut self, message: SharedMessage) {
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
                self.streams.attach(&self.service, sid, true).await;
            }
            SharedMessage::AgentInput {
                sid,
                text,
                context,
                attachments,
                preferred_mode,
            } => {
                self.service
                    .sessions
                    .send_prompt(sid, text, context, attachments, preferred_mode)
                    .await;
            }
            SharedMessage::AgentCancel { sid } => {
                self.service.sessions.cancel(sid).await;
            }
            SharedMessage::AgentApprove {
                sid,
                call_id,
                decision,
            } => {
                self.service.sessions.approve(sid, call_id, decision).await;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_and_attach(
        &mut self,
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
        let result = self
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
                self.service.processes.clone(),
                mcp_command,
                mcp_args,
                resume_acp_session_id,
            )
            .await;
        match result {
            Ok(()) => self.streams.attach(&self.service, sid, false).await,
            Err(message) => {
                let _ = self.outbound.send(ServiceMessage::Error { message });
            }
        }
    }
}

impl ServiceProtocolConnection for AcpServiceConnection {
    fn dispatch(&mut self, message: ClientMessage) -> RemoteFuture<'_, Result<(), ClientMessage>> {
        self.catalog.prune();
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
                self.streams.attach(&self.service, sid, false).await;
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
            other => Box::pin(async move {
                match other {
                    ClientMessage::SubscribeAgentCommands => {
                        self.streams.subscribe_commands(&self.service).await;
                    }
                    ClientMessage::AgentRequest {
                        request_id,
                        anchor,
                        request,
                    } => self.forwarder.forward_request(request_id, anchor, request),
                    ClientMessage::AgentQuery { request_id, query } => {
                        self.forwarder.forward_query(request_id, query);
                    }
                    ClientMessage::AgentQueryResult(result) => {
                        self.forwarder.resolve_query(result).await;
                    }
                    ClientMessage::AgentCommandResponse { request_id, result } => {
                        self.forwarder.resolve_command(request_id, result).await;
                    }
                    ClientMessage::Shared(shared) => self.dispatch_shared(shared).await,
                    ClientMessage::DetachAgentSession { sid } => {
                        self.streams.detach(&self.service, &sid).await;
                    }
                    ClientMessage::RebindAcpWorkspace { sid, cwd } => {
                        self.forwarder.rebind_workspace(sid, cwd).await;
                    }
                    ClientMessage::AcpSetSessionConfig {
                        sid,
                        request_id,
                        config_id,
                        value,
                    } => {
                        self.service
                            .sessions
                            .set_config(sid, request_id, config_id, value)
                            .await;
                    }
                    ClientMessage::AuthenticateAcpAgent { sid, method_id } => {
                        self.service.sessions.authenticate(sid, method_id).await;
                    }
                    ClientMessage::CloseAgentSession { sid } => {
                        self.service.sessions.close(sid.clone()).await;
                        self.streams.detach(&self.service, &sid).await;
                    }
                    ClientMessage::AgentToolResult {
                        request_id,
                        content,
                        is_error,
                    } => {
                        self.service
                            .broker
                            .resolve_tool(request_id, content, is_error)
                            .await;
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
                        self.spawn_and_attach(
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
                    ClientMessage::ListAcpSessions {
                        request_id,
                        agent_id,
                        agent_name,
                        command,
                        args,
                        env,
                        cwd,
                    } => self
                        .catalog
                        .list(request_id, agent_id, agent_name, command, args, env, cwd),
                    ClientMessage::CancelAcpSessionCatalog { request_id } => {
                        self.catalog.cancel(request_id);
                    }
                    unhandled => return Err(unhandled),
                }
                Ok(())
            }),
        }
    }
}
