use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::mpsc;
use vmux_api::protocol::{
    AcpSpawnWithMcp, AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId,
    ClientMessage, ServiceMessage, SharedMessage,
};

use super::AgentContent;
use super::broker::{DispatchCommand, ResolveCommand, ResolveQuery, ResolveTool};
use super::forwarders::{
    AbortHandle, AttachSession, CatalogListTask, CatalogTasks, DetachSession, RebindWithReply,
    SessionForwarders, SessionLauncher, SpawnWithMcp, SubscribeCommands,
};
use super::remote::{AuthenticateSession, RebindSessionCwd};
use super::runtime::{AcpService, ProcessQuery};

struct ForwardRequest {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    request_id: AgentRequestId,
    anchor: Option<vmux_ecs::ProcessId>,
    request: AgentRequest,
}

impl IntoFuture for ForwardRequest {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let message = match (DispatchCommand {
                broker: self.service.broker,
                request_id: self.request_id,
                anchor: self.anchor,
                request: self.request,
            })
            .await
            {
                Ok(result) => ServiceMessage::AgentCommandResult {
                    request_id: self.request_id,
                    result,
                },
                Err(message) => ServiceMessage::Error { message },
            };
            let _ = self.outbound.send(message);
        })
    }
}

struct ForwardQuery {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    request_id: AgentRequestId,
    query: AgentRequest,
}

impl IntoFuture for ForwardQuery {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let process_query =
                ProcessQuery::new(self.service.broker.clone(), self.service.processes);
            let message = match process_query.execute(self.request_id, &self.query).await {
                Ok(Some(message)) => message,
                Ok(None) => match self.service.broker.query(self.request_id, self.query).await {
                    Ok(message) => message,
                    Err(message) => ServiceMessage::Error { message },
                },
                Err(message) => ServiceMessage::Error { message },
            };
            let _ = self.outbound.send(message);
        })
    }
}

struct ResolveAgentQuery<'a> {
    service: &'a AcpService,
    result: AgentQueryResult,
}

impl<'a> IntoFuture for ResolveAgentQuery<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let request_id = self.result.request_id;
            let message = ServiceMessage::AgentQueryResult(self.result);
            let resolved = ResolveQuery {
                broker: self.service.broker.clone(),
                request_id,
                result: message.clone(),
            }
            .await;
            if !resolved && let Ok(content) = AgentContent::try_from(message) {
                ResolveTool {
                    broker: self.service.broker.clone(),
                    request_id,
                    content: content.content,
                    is_error: content.is_error,
                }
                .await;
            }
        })
    }
}

struct ResolveAgentCommand<'a> {
    service: &'a AcpService,
    request_id: AgentRequestId,
    result: AgentCommandResult,
}

impl<'a> IntoFuture for ResolveAgentCommand<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let resolved = ResolveCommand {
                broker: self.service.broker.clone(),
                request_id: self.request_id,
                result: self.result.clone(),
            }
            .await;
            if !resolved {
                let content = AgentContent::from(self.result);
                ResolveTool {
                    broker: self.service.broker.clone(),
                    request_id: self.request_id,
                    content: content.content,
                    is_error: content.is_error,
                }
                .await;
            }
        })
    }
}

struct SharedCommand<'a> {
    service: &'a AcpService,
    streams: &'a mut SessionForwarders,
    message: SharedMessage,
}

impl<'a> IntoFuture for SharedCommand<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            match self.message {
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
                    AttachSession {
                        streams: self.streams,
                        service: self.service,
                        sid,
                        include_status: true,
                    }
                    .await;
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
        })
    }
}

struct AgentControlDispatch<'a> {
    service: &'a AcpService,
    outbound: &'a mpsc::UnboundedSender<ServiceMessage>,
    streams: &'a mut SessionForwarders,
    message: ClientMessage,
}

impl<'a> IntoFuture for AgentControlDispatch<'a> {
    type Output = Result<(), ClientMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            match self.message {
                ClientMessage::SubscribeAgentCommands => {
                    SubscribeCommands {
                        streams: self.streams,
                        service: self.service,
                    }
                    .await;
                }
                ClientMessage::AgentRequest {
                    request_id,
                    anchor,
                    request,
                } => {
                    tokio::spawn(
                        ForwardRequest {
                            service: self.service.clone(),
                            outbound: self.outbound.clone(),
                            request_id,
                            anchor,
                            request,
                        }
                        .into_future(),
                    );
                }
                ClientMessage::AgentQuery { request_id, query } => {
                    tokio::spawn(
                        ForwardQuery {
                            service: self.service.clone(),
                            outbound: self.outbound.clone(),
                            request_id,
                            query,
                        }
                        .into_future(),
                    );
                }
                ClientMessage::AgentQueryResult(result) => {
                    ResolveAgentQuery {
                        service: self.service,
                        result,
                    }
                    .await;
                }
                ClientMessage::AgentCommandResponse { request_id, result } => {
                    ResolveAgentCommand {
                        service: self.service,
                        request_id,
                        result,
                    }
                    .await;
                }
                ClientMessage::AgentToolResult {
                    request_id,
                    content,
                    is_error,
                } => {
                    ResolveTool {
                        broker: self.service.broker.clone(),
                        request_id,
                        content,
                        is_error,
                    }
                    .await;
                }
                unhandled => return Err(unhandled),
            }
            Ok(())
        })
    }
}

struct SessionControlDispatch<'a> {
    service: &'a AcpService,
    outbound: &'a mpsc::UnboundedSender<ServiceMessage>,
    streams: &'a mut SessionForwarders,
    catalog: &'a mut CatalogTasks,
    message: ClientMessage,
}

impl<'a> IntoFuture for SessionControlDispatch<'a> {
    type Output = Result<(), ClientMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            match self.message {
                ClientMessage::Shared(message) => {
                    SharedCommand {
                        service: self.service,
                        streams: self.streams,
                        message,
                    }
                    .await;
                }
                ClientMessage::DetachAgentSession { sid } => {
                    DetachSession {
                        streams: self.streams,
                        service: self.service,
                        sid: &sid,
                    }
                    .await;
                }
                ClientMessage::RebindAcpWorkspace { sid, cwd } => {
                    let result = RebindSessionCwd {
                        sessions: self.service.sessions.clone(),
                        sid,
                        cwd: PathBuf::from(cwd),
                    }
                    .await;
                    if let Err(message) = result {
                        let _ = self.outbound.send(ServiceMessage::Error { message });
                    }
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
                    AuthenticateSession {
                        sessions: self.service.sessions.clone(),
                        sid,
                        method_id,
                    }
                    .await;
                }
                ClientMessage::CloseAgentSession { sid } => {
                    self.service.sessions.close(sid.clone()).await;
                    DetachSession {
                        streams: self.streams,
                        service: self.service,
                        sid: &sid,
                    }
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
                } => {
                    self.catalog.tasks.remove(&request_id);
                    let handle = AbortHandle::from(CatalogListTask {
                        outbound: self.catalog.outbound.clone(),
                        request_id,
                        agent_id,
                        agent_name,
                        command,
                        args,
                        env,
                        cwd,
                    });
                    self.catalog.tasks.insert(request_id, handle);
                }
                ClientMessage::CancelAcpSessionCatalog { request_id } => {
                    self.catalog.tasks.remove(&request_id);
                }
                unhandled => return Err(unhandled),
            }
            Ok(())
        })
    }
}

pub(super) struct AcpServiceConnection {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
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
            launcher: SessionLauncher {
                service: service.clone(),
                outbound: outbound.clone(),
            },
            streams: SessionForwarders::from(outbound.clone()),
            catalog: CatalogTasks::from(outbound.clone()),
            outbound,
            service,
        }
    }

    pub(super) async fn dispatch(&mut self, message: ClientMessage) -> Result<(), ClientMessage> {
        self.catalog.tasks.retain(|_, task| !task.0.is_finished());
        match message {
            ClientMessage::SpawnAcpAgentWithMcp(spawn) => {
                SpawnWithMcp {
                    launcher: &self.launcher,
                    streams: &mut self.streams,
                    spawn: *spawn,
                }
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
                SpawnWithMcp {
                    launcher: &self.launcher,
                    streams: &mut self.streams,
                    spawn: AcpSpawnWithMcp {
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
                }
                .await;
                Ok(())
            }
            ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid,
                cwd,
            } => {
                RebindWithReply {
                    launcher: &self.launcher,
                    request_id,
                    sid,
                    cwd,
                }
                .await;
                Ok(())
            }
            message => {
                let Err(message) = (AgentControlDispatch {
                    service: &self.service,
                    outbound: &self.outbound,
                    streams: &mut self.streams,
                    message,
                })
                .await
                else {
                    return Ok(());
                };
                SessionControlDispatch {
                    service: &self.service,
                    outbound: &self.outbound,
                    streams: &mut self.streams,
                    catalog: &mut self.catalog,
                    message,
                }
                .await
            }
        }
    }
}
