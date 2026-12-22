use std::collections::HashMap;
use std::path::PathBuf;

use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use vmux_api::protocol::{AcpSpawnWithMcp, AgentRequestId, ServiceMessage};

use super::catalog::CatalogRequest;
use super::runtime::AcpService;

pub(super) struct SessionForwarders {
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    command_subscription: Option<JoinHandle<()>>,
    sessions: HashMap<String, JoinHandle<()>>,
}

impl SessionForwarders {
    pub(super) fn new(outbound: mpsc::UnboundedSender<ServiceMessage>) -> Self {
        Self {
            outbound,
            command_subscription: None,
            sessions: HashMap::new(),
        }
    }

    pub(super) async fn subscribe_commands(&mut self, service: &AcpService) {
        service.broker.subscribe_browser(&self.outbound).await;
        for sid in self.sessions.keys() {
            service.broker.attach_browser(sid, &self.outbound).await;
        }
        if let Some(task) = self.command_subscription.take() {
            task.abort();
        }
        let mut messages = service.outbound.subscribe();
        let outbound = self.outbound.clone();
        self.command_subscription = Some(tokio::spawn(async move {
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

    pub(super) async fn attach(&mut self, service: &AcpService, sid: String, include_status: bool) {
        let Some(mut messages) = service.sessions.subscribe(sid.clone()).await else {
            return;
        };
        let mut snapshots: Vec<ServiceMessage> = [
            service.sessions.snapshot(sid.clone()).await,
            service.sessions.agent_info(sid.clone()).await,
            service.sessions.config_state(sid.clone()).await,
        ]
        .into_iter()
        .flatten()
        .collect();
        if include_status {
            snapshots.extend(service.sessions.status(sid.clone()).await);
        }
        for message in snapshots {
            if self.outbound.send(message).is_err() {
                return;
            }
        }
        self.detach(service, &sid).await;
        if self.command_subscription.is_some() {
            service.broker.attach_browser(&sid, &self.outbound).await;
        }
        let outbound = self.outbound.clone();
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
        self.sessions.insert(sid, task);
    }

    pub(super) async fn detach(&mut self, service: &AcpService, sid: &str) {
        if let Some(task) = self.sessions.remove(sid) {
            task.abort();
        }
        service.broker.detach_browser(sid, &self.outbound).await;
    }
}

impl Drop for SessionForwarders {
    fn drop(&mut self) {
        if let Some(task) = self.command_subscription.take() {
            task.abort();
        }
        for (_, task) in self.sessions.drain() {
            task.abort();
        }
    }
}

pub(super) struct SessionLauncher {
    service: AcpService,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl SessionLauncher {
    pub(super) fn new(
        service: AcpService,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Self {
        Self { service, outbound }
    }

    pub(super) async fn spawn_with_mcp(
        &self,
        streams: &mut SessionForwarders,
        spawn: AcpSpawnWithMcp,
    ) {
        let sid = spawn.sid.clone();
        let result = self
            .service
            .sessions
            .spawn_with_mcp(
                spawn.sid,
                spawn.agent_id,
                spawn.command,
                spawn.args,
                spawn.env,
                PathBuf::from(spawn.cwd),
                spawn.anchor,
                self.service.processes.clone(),
                spawn.mcp_command,
                spawn.mcp_args,
                spawn.managed_mcp_servers,
                spawn.resume_acp_session_id,
            )
            .await;
        match result {
            Ok(()) => streams.attach(&self.service, sid, false).await,
            Err(message) => {
                let _ = self.outbound.send(ServiceMessage::Error { message });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn spawn(
        &self,
        streams: &mut SessionForwarders,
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
            Ok(()) => streams.attach(&self.service, sid, false).await,
            Err(message) => {
                let _ = self.outbound.send(ServiceMessage::Error { message });
            }
        }
    }

    pub(super) async fn rebind_with_reply(
        &self,
        request_id: AgentRequestId,
        sid: String,
        cwd: String,
    ) {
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
    }
}

pub(super) struct CatalogTasks {
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    tasks: HashMap<u64, JoinHandle<()>>,
}

impl CatalogTasks {
    pub(super) fn new(outbound: mpsc::UnboundedSender<ServiceMessage>) -> Self {
        Self {
            outbound,
            tasks: HashMap::new(),
        }
    }

    pub(super) fn prune(&mut self) {
        self.tasks.retain(|_, task| !task.is_finished());
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn list(
        &mut self,
        request_id: u64,
        agent_id: String,
        agent_name: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: String,
    ) {
        if let Some(task) = self.tasks.remove(&request_id) {
            task.abort();
        }
        let outbound = self.outbound.clone();
        let task = tokio::spawn(async move {
            let result = CatalogRequest {
                command,
                args,
                env,
                cwd: PathBuf::from(cwd),
            }
            .list()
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
        self.tasks.insert(request_id, task);
    }

    pub(super) fn cancel(&mut self, request_id: u64) {
        if let Some(task) = self.tasks.remove(&request_id) {
            task.abort();
        }
    }
}

impl Drop for CatalogTasks {
    fn drop(&mut self) {
        for (_, task) in self.tasks.drain() {
            task.abort();
        }
    }
}
