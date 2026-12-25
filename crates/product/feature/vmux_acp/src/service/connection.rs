use std::path::PathBuf;

use tokio::sync::mpsc;
use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
    ServiceMessage, SharedMessage,
};

use super::AgentContent;
use super::forwarders::{CatalogTasks, SessionForwarders, SessionLauncher};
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

struct SharedCommandHandler {
    service: AcpService,
}

impl SharedCommandHandler {
    async fn dispatch(&self, streams: &mut SessionForwarders, message: SharedMessage) {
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
                streams.attach(&self.service, sid, true).await;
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
}

struct ControlDispatcher<'a> {
    service: AcpService,
    forwarder: &'a AgentForwarder,
    streams: &'a mut SessionForwarders,
    catalog: &'a mut CatalogTasks,
}

impl ControlDispatcher<'_> {
    async fn dispatch(self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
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
            ClientMessage::AgentQueryResult(result) => self.forwarder.resolve_query(result).await,
            ClientMessage::AgentCommandResponse { request_id, result } => {
                self.forwarder.resolve_command(request_id, result).await;
            }
            ClientMessage::Shared(shared) => {
                SharedCommandHandler {
                    service: self.service.clone(),
                }
                .dispatch(self.streams, shared)
                .await;
            }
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
    }
}

pub(super) struct AcpServiceConnection {
    service: AcpService,
    forwarder: AgentForwarder,
    launcher: SessionLauncher,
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
            launcher: SessionLauncher::new(service.clone(), outbound.clone()),
            streams: SessionForwarders::new(outbound.clone()),
            catalog: CatalogTasks::new(outbound),
            service,
        }
    }

    pub(super) async fn dispatch(&mut self, message: ClientMessage) -> Result<(), ClientMessage> {
        self.catalog.prune();
        match message {
            ClientMessage::SpawnAcpAgentWithMcp(spawn) => {
                self.launcher
                    .spawn_with_mcp(&mut self.streams, *spawn)
                    .await;
                Ok(())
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
                self.launcher
                    .spawn_with_mcp(
                        &mut self.streams,
                        vmux_api::protocol::AcpSpawnWithMcp {
                            sid,
                            agent_id,
                            command,
                            args,
                            env,
                            cwd,
                            anchor,
                            mcp_command,
                            mcp_args,
                            managed_mcp_servers: Vec::new(),
                            resume_acp_session_id,
                        },
                    )
                    .await;
                Ok(())
            }
            ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid,
                cwd,
            } => {
                self.launcher.rebind_with_reply(request_id, sid, cwd).await;
                Ok(())
            }
            other => {
                ControlDispatcher {
                    service: self.service.clone(),
                    forwarder: &self.forwarder,
                    streams: &mut self.streams,
                    catalog: &mut self.catalog,
                }
                .dispatch(other)
                .await
            }
        }
    }
}
