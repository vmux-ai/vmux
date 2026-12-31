use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::{AcpSpawnWithMcp, AgentRequest, AgentRequestId, ServiceMessage};

use super::broker::{
    AttachBrowser, DetachBrowser, DispatchCommand, DispatchQuery, SubscribeBrowser,
};
use super::catalog::CatalogRequest;
use super::remote::{
    AgentInfoSession, ConfigStateSession, RebindSessionCwd, SnapshotSession, StatusSession,
    SubscribeSession,
};
use super::runtime::{AcpService, ProcessQuery};
use crate::acp::AcpSpawnSession;

pub(super) struct ForwardRequest {
    pub(super) service: AcpService,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
    pub(super) request_id: AgentRequestId,
    pub(super) anchor: Option<vmux_ecs::ProcessId>,
    pub(super) request: AgentRequest,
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

pub(super) struct ForwardQuery {
    pub(super) service: AcpService,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
    pub(super) request_id: AgentRequestId,
    pub(super) query: AgentRequest,
}

impl IntoFuture for ForwardQuery {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let message = match (ProcessQuery {
                broker: self.service.broker.clone(),
                processes: self.service.processes,
                request_id: self.request_id,
                request: &self.query,
            })
            .await
            {
                Ok(Some(message)) => message,
                Ok(None) => match (DispatchQuery {
                    broker: self.service.broker,
                    request_id: self.request_id,
                    query: self.query,
                })
                .await
                {
                    Ok(message) => message,
                    Err(message) => ServiceMessage::Error { message },
                },
                Err(message) => ServiceMessage::Error { message },
            };
            let _ = self.outbound.send(message);
        })
    }
}

pub(super) struct AbortHandle(pub(super) JoinHandle<()>);

impl Drop for AbortHandle {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct SessionForwarders {
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    command_subscription: Option<AbortHandle>,
    sessions: HashMap<String, AbortHandle>,
}

impl From<mpsc::UnboundedSender<ServiceMessage>> for SessionForwarders {
    fn from(outbound: mpsc::UnboundedSender<ServiceMessage>) -> Self {
        Self {
            outbound,
            command_subscription: None,
            sessions: HashMap::new(),
        }
    }
}

pub(super) struct SubscribeCommands<'a> {
    pub(super) streams: &'a mut SessionForwarders,
    pub(super) service: &'a AcpService,
}

impl<'a> IntoFuture for SubscribeCommands<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            SubscribeBrowser {
                broker: self.service.broker.clone(),
                outbound: self.streams.outbound.clone(),
            }
            .await;
            for sid in self.streams.sessions.keys() {
                AttachBrowser {
                    broker: self.service.broker.clone(),
                    sid: sid.clone(),
                    outbound: self.streams.outbound.clone(),
                }
                .await;
            }
            self.streams.command_subscription = None;
            let mut messages = self.service.outbound.subscribe();
            let outbound = self.streams.outbound.clone();
            self.streams.command_subscription = Some(AbortHandle(tokio::spawn(async move {
                loop {
                    match messages.recv().await {
                        Ok(message) => {
                            if outbound.send(message).is_err() {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(dropped)) => {
                            tracing::warn!(dropped, "agent stream lagged; frames were dropped");
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            })));
        })
    }
}

pub(super) struct AttachSession<'a> {
    pub(super) streams: &'a mut SessionForwarders,
    pub(super) service: &'a AcpService,
    pub(super) sid: String,
    pub(super) include_status: bool,
}

impl<'a> IntoFuture for AttachSession<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(mut messages) = SubscribeSession {
                sessions: self.service.sessions.clone(),
                sid: self.sid.clone(),
            }
            .await
            else {
                return;
            };
            let mut snapshots: Vec<ServiceMessage> = [
                SnapshotSession {
                    sessions: self.service.sessions.clone(),
                    sid: self.sid.clone(),
                }
                .await,
                AgentInfoSession {
                    sessions: self.service.sessions.clone(),
                    sid: self.sid.clone(),
                }
                .await,
                ConfigStateSession {
                    sessions: self.service.sessions.clone(),
                    sid: self.sid.clone(),
                }
                .await,
            ]
            .into_iter()
            .flatten()
            .collect();
            if self.include_status {
                snapshots.extend(
                    StatusSession {
                        sessions: self.service.sessions.clone(),
                        sid: self.sid.clone(),
                    }
                    .await,
                );
            }
            for message in snapshots {
                if self.streams.outbound.send(message).is_err() {
                    return;
                }
            }
            DetachSession {
                streams: self.streams,
                service: self.service,
                sid: &self.sid,
            }
            .await;
            if self.streams.command_subscription.is_some() {
                AttachBrowser {
                    broker: self.service.broker.clone(),
                    sid: self.sid.clone(),
                    outbound: self.streams.outbound.clone(),
                }
                .await;
            }
            let outbound = self.streams.outbound.clone();
            let task = tokio::spawn(async move {
                loop {
                    match messages.recv().await {
                        Ok(message) => {
                            if outbound.send(message).is_err() {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(dropped)) => {
                            tracing::warn!(dropped, "service stream lagged; frames were dropped");
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            });
            self.streams.sessions.insert(self.sid, AbortHandle(task));
        })
    }
}

pub(super) struct DetachSession<'a> {
    pub(super) streams: &'a mut SessionForwarders,
    pub(super) service: &'a AcpService,
    pub(super) sid: &'a str,
}

impl<'a> IntoFuture for DetachSession<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.streams.sessions.remove(self.sid);
            DetachBrowser {
                broker: self.service.broker.clone(),
                sid: self.sid.to_string(),
                outbound: self.streams.outbound.clone(),
            }
            .await;
        })
    }
}

pub(super) struct SessionLauncher {
    pub(super) service: AcpService,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

pub(super) struct SpawnWithMcp<'a> {
    pub(super) launcher: &'a SessionLauncher,
    pub(super) streams: &'a mut SessionForwarders,
    pub(super) spawn: AcpSpawnWithMcp,
}

impl<'a> IntoFuture for SpawnWithMcp<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let sid = self.spawn.sid.clone();
            let result = AcpSpawnSession {
                sessions: self.launcher.service.sessions.clone(),
                spawn: self.spawn,
                processes: self.launcher.service.processes.clone(),
            }
            .await;
            match result {
                Ok(()) => {
                    AttachSession {
                        streams: self.streams,
                        service: &self.launcher.service,
                        sid,
                        include_status: false,
                    }
                    .await;
                }
                Err(message) => {
                    let _ = self
                        .launcher
                        .outbound
                        .send(ServiceMessage::Error { message });
                }
            }
        })
    }
}

pub(super) struct RebindWithReply<'a> {
    pub(super) launcher: &'a SessionLauncher,
    pub(super) request_id: AgentRequestId,
    pub(super) sid: String,
    pub(super) cwd: String,
}

impl<'a> IntoFuture for RebindWithReply<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let result = RebindSessionCwd {
                sessions: self.launcher.service.sessions.clone(),
                sid: self.sid.clone(),
                cwd: PathBuf::from(&self.cwd),
            }
            .await;
            let (cwd, error) = match result {
                Ok(cwd) => (cwd.to_string_lossy().into_owned(), None),
                Err(error) => (self.cwd, Some(error)),
            };
            let _ = self
                .launcher
                .outbound
                .send(ServiceMessage::AcpWorkspaceRebindResult {
                    request_id: self.request_id,
                    sid: self.sid,
                    cwd,
                    error,
                });
        })
    }
}

pub(super) struct CatalogTasks {
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
    pub(super) tasks: HashMap<u64, AbortHandle>,
}

impl From<mpsc::UnboundedSender<ServiceMessage>> for CatalogTasks {
    fn from(outbound: mpsc::UnboundedSender<ServiceMessage>) -> Self {
        Self {
            outbound,
            tasks: HashMap::new(),
        }
    }
}

pub(super) struct CatalogListTask {
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
    pub(super) request_id: u64,
    pub(super) agent_id: String,
    pub(super) agent_name: String,
    pub(super) command: String,
    pub(super) args: Vec<String>,
    pub(super) env: Vec<(String, String)>,
    pub(super) cwd: String,
}

impl From<CatalogListTask> for AbortHandle {
    fn from(task: CatalogListTask) -> Self {
        Self(tokio::spawn(async move {
            let result = CatalogRequest {
                command: task.command,
                args: task.args,
                env: task.env,
                cwd: PathBuf::from(task.cwd),
            }
            .await;
            let (supported, sessions, error) = match result {
                Ok(result) => (result.supported, result.sessions, None),
                Err(error) => (false, Vec::new(), Some(error)),
            };
            let _ = task.outbound.send(ServiceMessage::AcpSessionCatalog {
                request_id: task.request_id,
                agent_id: task.agent_id,
                agent_name: task.agent_name,
                supported,
                sessions,
                error,
            });
        }))
    }
}
