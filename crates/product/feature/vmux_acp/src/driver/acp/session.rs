use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::schema::v1::{
    AuthMethod, AuthenticateRequest, CancelNotification, InitializeRequest, LoadSessionRequest,
    McpServer, NewSessionRequest, PromptCapabilities, SessionId,
};
use agent_client_protocol::{Agent, ConnectionTo};
use tokio::sync::mpsc;
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision, AuthenticationMethod, ServiceMessage};

use super::mcp::AcpMcpServers;
use super::protocol::{AcpAgentInfo, AcpConfigStateInput};
use super::shared::AcpShared;
use super::{AcpDriver, AcpDriverInputs};

pub(super) struct StartupSession {
    shared: Arc<AcpShared>,
    connection: ConnectionTo<Agent>,
    methods: Vec<AuthMethod>,
}

impl StartupSession {
    pub(super) fn new(
        shared: Arc<AcpShared>,
        connection: ConnectionTo<Agent>,
        methods: Vec<AuthMethod>,
    ) -> Self {
        Self {
            shared,
            connection,
            methods,
        }
    }

    async fn request_session(
        &self,
        resume: Option<&str>,
        servers: &[McpServer],
    ) -> Result<(SessionId, AcpConfigStateInput), agent_client_protocol::Error> {
        if let Some(id) = resume {
            let mut request = LoadSessionRequest::new(id.to_string(), self.shared.cwd());
            request.mcp_servers = servers.to_vec();
            let response = self.connection.send_request(request).block_task().await?;
            Ok((
                SessionId::new(id.to_string()),
                AcpConfigStateInput {
                    config_options: response.config_options.unwrap_or_default(),
                    modes: response.modes,
                },
            ))
        } else {
            let mut request = NewSessionRequest::new(self.shared.cwd());
            request.mcp_servers = servers.to_vec();
            let response = self.connection.send_request(request).block_task().await?;
            Ok((
                response.session_id,
                AcpConfigStateInput {
                    config_options: response.config_options.unwrap_or_default(),
                    modes: response.modes,
                },
            ))
        }
    }

    pub(super) async fn establish(
        &mut self,
        resume: Option<String>,
        load_supported: bool,
        servers: &[McpServer],
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Result<SessionId, String> {
        if resume.is_some() && !load_supported {
            return Err("agent does not support resuming saved sessions".into());
        }
        let resume_requested = resume.is_some();
        if resume_requested {
            self.shared.projection.begin_history_replay();
        }
        loop {
            let response = {
                let operation = tokio::time::timeout(
                    AcpDriver::STARTUP_TIMEOUT,
                    self.request_session(resume.as_deref(), servers),
                );
                tokio::pin!(operation);
                tokio::select! {
                    biased;
                    _ = closes.recv() => {
                        if resume_requested {
                            self.shared.projection.finish_history_replay(false);
                        }
                        return Err("ACP session startup cancelled".into());
                    }
                    _ = cancels.recv() => {
                        if resume_requested {
                            self.shared.projection.finish_history_replay(false);
                        }
                        return Err("ACP session startup cancelled".into());
                    }
                    response = &mut operation => response,
                }
            };
            match response {
                Ok(Ok((id, config))) => {
                    self.shared.projection.config_state(config);
                    if resume_requested {
                        self.shared.projection.finish_history_replay(true);
                    }
                    self.shared.emit(ServiceMessage::AcpSessionCreated {
                        sid: self.shared.sid.clone(),
                        acp_session_id: id.to_string(),
                    });
                    return Ok(id);
                }
                Ok(Err(error)) if error.code == agent_client_protocol::ErrorCode::AuthRequired => {
                    if let Err(error) = self.authenticate(auths, cancels, closes).await {
                        if resume_requested {
                            self.shared.projection.finish_history_replay(false);
                        }
                        return Err(error);
                    }
                }
                Ok(Err(error)) => {
                    if resume_requested {
                        self.shared.projection.finish_history_replay(false);
                    }
                    let method = if resume_requested {
                        "session/load"
                    } else {
                        "session/new"
                    };
                    return Err(format!("{method} failed: {error}"));
                }
                Err(_) => {
                    if resume_requested {
                        self.shared.projection.finish_history_replay(false);
                    }
                    return Err("ACP session startup timed out".into());
                }
            }
        }
    }

    fn status(&self, pending: bool) {
        let mut methods = Vec::new();
        for method in &self.methods {
            methods.push(AuthenticationMethod {
                id: method.id().to_string(),
                name: method.name().to_string(),
                description: method.description().unwrap_or_default().to_string(),
            });
        }
        self.shared
            .projection
            .status(AgentRunStatus::AuthenticationRequired {
                methods: Box::new(methods),
                pending,
            });
    }

    pub(super) async fn authenticate(
        &mut self,
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Result<(), String> {
        self.status(false);
        loop {
            let method_id = tokio::select! {
                biased;
                _ = closes.recv() => return Err("authentication cancelled".into()),
                _ = cancels.recv() => return Err("authentication cancelled".into()),
                method_id = auths.recv() => match method_id {
                    Some(method_id) => method_id,
                    None => return Err("authentication connection closed".into()),
                },
            };
            if !self
                .methods
                .iter()
                .any(|method| method.id().to_string() == method_id)
            {
                continue;
            }
            self.status(true);
            let request = AuthenticateRequest::new(method_id);
            let connection = self.connection.clone();
            let operation = tokio::time::timeout(
                std::time::Duration::from_secs(300),
                connection.send_request(request).block_task(),
            );
            tokio::pin!(operation);
            let result = loop {
                tokio::select! {
                    biased;
                    _ = closes.recv() => return Err("authentication cancelled".into()),
                    _ = cancels.recv() => return Err("authentication cancelled".into()),
                    auth = auths.recv() => match auth {
                        Some(_) => {}
                        None => return Err("authentication cancelled".into()),
                    },
                    result = &mut operation => break result,
                }
            };
            match result {
                Ok(Ok(_)) => {
                    self.shared.projection.status(AgentRunStatus::Starting);
                    return Ok(());
                }
                _ => self.status(false),
            }
        }
    }
}

impl AcpDriver {
    pub(super) async fn drive_session(
        cx: ConnectionTo<Agent>,
        mcp_servers: AcpMcpServers,
        resume: Option<String>,
        shared: Arc<AcpShared>,
        inputs: AcpDriverInputs,
    ) -> Result<(), agent_client_protocol::Error> {
        let AcpDriverInputs {
            mut prompts,
            mut approvals,
            mut configs,
            mut auths,
            mut cancels,
            mut closes,
        } = inputs;
        let Some((mut session_id, prompt_capabilities, mcp_servers)) = Self::initialize_session(
            &cx,
            &mcp_servers,
            resume,
            &shared,
            &mut auths,
            &mut cancels,
            &mut closes,
        )
        .await
        else {
            return Ok(());
        };
        shared.mark_startup_ready();
        loop {
            tokio::select! {
                biased;
                close = closes.recv() => {
                    if let Some(sid) = &session_id {
                        let _ = cx.send_notification(CancelNotification::new(sid.clone()));
                    }
                    let _ = close;
                    break;
                }
                cancel = cancels.recv() => {
                    if cancel.is_none() {
                        break;
                    }
                    shared.cancel_requested.store(true, Ordering::SeqCst);
                    for (_id, tx) in shared.pending_perms.lock().unwrap().drain() {
                        let _ = tx.send(ApprovalDecision::Deny);
                    }
                    if let Some(sid) = &session_id {
                        let _ = cx.send_notification(CancelNotification::new(sid.clone()));
                    }
                }
                auth = auths.recv() => {
                    if auth.is_none() {
                        break;
                    }
                }
                approval = approvals.recv() => {
                    let Some(approval) = approval else {
                        break;
                    };
                    if let Some(tx) = shared.pending_perms.lock().unwrap().remove(&approval.call_id) {
                        let _ = tx.send(approval.decision);
                    }
                }
                config = configs.recv() => {
                    let Some(config) = config else {
                        break;
                    };
                    Self::handle_set_config(
                        &cx,
                        session_id.as_ref(),
                        &shared,
                        config.request_id,
                        config.config_id,
                        config.value,
                    )
                    .await;
                }
                prompt = prompts.recv() => {
                    let Some(prompt) = prompt else {
                        break;
                    };
                    Self::handle_user_input(
                        &cx,
                        &mut session_id,
                        &mcp_servers,
                        &prompt_capabilities,
                        &shared,
                        prompt.text,
                        prompt.context,
                        prompt.attachments,
                        prompt.preferred_mode,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }

    async fn initialize_session(
        cx: &ConnectionTo<Agent>,
        mcp_servers: &AcpMcpServers,
        resume: Option<String>,
        shared: &Arc<AcpShared>,
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Option<(Option<SessionId>, PromptCapabilities, Vec<McpServer>)> {
        let mut init = InitializeRequest::new(ProtocolVersion::V1);
        init.client_capabilities.fs.read_text_file = true;
        init.client_capabilities.fs.write_text_file = true;
        init.client_capabilities.terminal = true;
        let operation = tokio::time::timeout(
            AcpDriver::STARTUP_TIMEOUT,
            cx.send_request(init).block_task(),
        );
        tokio::pin!(operation);
        let initialized = tokio::select! {
            biased;
            _ = closes.recv() => return None,
            _ = cancels.recv() => return None,
            result = &mut operation => result,
        };
        let init_resp = match initialized {
            Ok(Ok(resp)) => resp,
            Ok(Err(err)) => {
                shared.fail_startup(format!(
                    "agent failed to start: {err}{}",
                    shared.stderr_detail()
                ));
                return None;
            }
            Err(_) => {
                shared.fail_startup(format!(
                    "agent did not start within {}s{}",
                    AcpDriver::STARTUP_TIMEOUT.as_secs(),
                    shared.stderr_detail()
                ));
                return None;
            }
        };
        tracing::info!(target: "acp", sid = %shared.sid, "initialize answered");
        let prompt_capabilities = init_resp.agent_capabilities.prompt_capabilities.clone();
        let mcp_servers =
            mcp_servers.for_capabilities(&init_resp.agent_capabilities.mcp_capabilities);
        if let Some(name) = AcpAgentInfo(init_resp.agent_info.as_ref()).display_name() {
            shared.projection.agent_info(name);
        }
        let mut startup =
            StartupSession::new(Arc::clone(shared), cx.clone(), init_resp.auth_methods);
        let session_id = match startup
            .establish(
                resume,
                init_resp.agent_capabilities.load_session,
                &mcp_servers,
                auths,
                cancels,
                closes,
            )
            .await
        {
            Ok(id) => Some(id),
            Err(error) => {
                shared.fail_startup(error);
                return None;
            }
        };
        Some((session_id, prompt_capabilities, mcp_servers))
    }

    #[cfg(test)]
    pub(super) async fn load_requested_session<F, Fut, E>(
        &self,
        resume: Option<String>,
        load_supported: bool,
        load: F,
    ) -> Result<Option<SessionId>, String>
    where
        F: FnOnce(SessionId) -> Fut,
        Fut: Future<Output = Result<(), E>>,
        E: std::fmt::Display,
    {
        let Some(resume) = resume else {
            return Ok(None);
        };
        if !load_supported {
            return Err("agent does not support resuming saved sessions".to_string());
        }
        let sid = SessionId::new(resume);
        load(sid.clone())
            .await
            .map_err(|error| format!("session/load failed for {sid}: {error}"))?;
        Ok(Some(sid))
    }

    #[cfg(test)]
    pub(super) async fn ensure_session<F, Fut, E>(
        &self,
        session_id: &mut Option<SessionId>,
        create: F,
    ) -> Result<(SessionId, bool), E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<SessionId, E>>,
    {
        if let Some(sid) = session_id.clone() {
            return Ok((sid, false));
        }
        let sid = create().await?;
        *session_id = Some(sid.clone());
        Ok((sid, true))
    }
}
