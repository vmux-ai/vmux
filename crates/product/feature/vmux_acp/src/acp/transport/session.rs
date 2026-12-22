#[cfg(test)]
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::schema::v1::{
    AuthMethod, AuthenticateRequest, CancelNotification, InitializeRequest, LoadSessionRequest,
    McpServer, NewSessionRequest, PromptCapabilities, SessionId,
};
use agent_client_protocol::{Agent, ConnectionTo};
use tokio::sync::mpsc;
use vmux_api::protocol::{AgentRunStatus, AuthenticationMethod, ServiceMessage};

use super::AcpTransportInputs;
use super::mcp::AcpMcpServers;
use super::prompt::{PromptDispatch, SessionConfigDispatch};
use super::protocol::{AcpAgentInfo, AcpConfigStateInput};
use super::shared::AcpShared;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);

struct SessionAuthenticator {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

impl SessionAuthenticator {
    fn auth_status(&self, methods: &[AuthMethod], pending: bool) {
        let mut items = Vec::new();
        for method in methods {
            items.push(AuthenticationMethod {
                id: method.id().to_string(),
                name: method.name().to_string(),
                description: method.description().unwrap_or_default().to_string(),
            });
        }
        self.shared
            .projection
            .status(AgentRunStatus::AuthenticationRequired {
                methods: Box::new(items),
                pending,
            });
    }

    async fn authenticate(
        &self,
        methods: &[AuthMethod],
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Result<(), String> {
        self.auth_status(methods, false);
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
            if !methods
                .iter()
                .any(|method| method.id().to_string() == method_id)
            {
                continue;
            }
            self.auth_status(methods, true);
            let request = AuthenticateRequest::new(method_id);
            let conn = self.cx.clone();
            let operation = tokio::time::timeout(
                Duration::from_secs(300),
                conn.send_request(request).block_task(),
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
                _ => self.auth_status(methods, false),
            }
        }
    }
}

struct SessionRequest {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

impl SessionRequest {
    async fn send(
        &self,
        resume: Option<&str>,
        servers: &[McpServer],
    ) -> Result<(SessionId, AcpConfigStateInput), agent_client_protocol::Error> {
        if let Some(id) = resume {
            let mut request = LoadSessionRequest::new(id.to_string(), self.shared.cwd());
            request.mcp_servers = servers.to_vec();
            let response = self.cx.send_request(request).block_task().await?;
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
            let response = self.cx.send_request(request).block_task().await?;
            Ok((
                response.session_id,
                AcpConfigStateInput {
                    config_options: response.config_options.unwrap_or_default(),
                    modes: response.modes,
                },
            ))
        }
    }
}

pub(super) struct SessionEstablisher {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

impl SessionEstablisher {
    pub(super) fn new(cx: ConnectionTo<Agent>, shared: Arc<AcpShared>) -> Self {
        Self { cx, shared }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn establish(
        &self,
        methods: &[AuthMethod],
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
        let requester = SessionRequest {
            cx: self.cx.clone(),
            shared: self.shared.clone(),
        };
        loop {
            let response = {
                let operation = tokio::time::timeout(
                    STARTUP_TIMEOUT,
                    requester.send(resume.as_deref(), servers),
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
                    let authenticator = SessionAuthenticator {
                        cx: self.cx.clone(),
                        shared: self.shared.clone(),
                    };
                    if let Err(error) = authenticator
                        .authenticate(methods, auths, cancels, closes)
                        .await
                    {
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

    #[cfg(test)]
    pub(super) async fn load_requested_session<F, Fut, E>(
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
}

struct SessionInitializer {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

impl SessionInitializer {
    async fn initialize(
        &self,
        mcp_servers: &AcpMcpServers,
        resume: Option<String>,
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Option<(Option<SessionId>, PromptCapabilities, Vec<McpServer>)> {
        let mut init = InitializeRequest::new(ProtocolVersion::V1);
        init.client_capabilities.fs.read_text_file = true;
        init.client_capabilities.fs.write_text_file = true;
        init.client_capabilities.terminal = true;
        let operation =
            tokio::time::timeout(STARTUP_TIMEOUT, self.cx.send_request(init).block_task());
        tokio::pin!(operation);
        let initialized = tokio::select! {
            biased;
            _ = closes.recv() => {
                self.shared.startup.fail(
                    &self.shared.projection,
                    "ACP session closed during startup".into(),
                );
                return None;
            }
            _ = cancels.recv() => {
                self.shared.startup.fail(
                    &self.shared.projection,
                    "ACP session startup cancelled".into(),
                );
                return None;
            }
            result = &mut operation => result,
        };
        let init_resp = match initialized {
            Ok(Ok(resp)) => resp,
            Ok(Err(err)) => {
                self.shared.startup.fail(
                    &self.shared.projection,
                    format!(
                        "agent failed to start: {err}{}",
                        self.shared.startup.stderr_detail()
                    ),
                );
                return None;
            }
            Err(_) => {
                self.shared.startup.fail(
                    &self.shared.projection,
                    format!(
                        "agent did not start within {}s{}",
                        STARTUP_TIMEOUT.as_secs(),
                        self.shared.startup.stderr_detail()
                    ),
                );
                return None;
            }
        };
        tracing::info!(target: "acp", sid = %self.shared.sid, "initialize answered");
        let prompt_capabilities = init_resp.agent_capabilities.prompt_capabilities.clone();
        let mcp_servers =
            mcp_servers.for_capabilities(&init_resp.agent_capabilities.mcp_capabilities);
        if let Some(name) = AcpAgentInfo(init_resp.agent_info.as_ref()).display_name() {
            self.shared.projection.agent_info(name);
        }
        let establisher = SessionEstablisher::new(self.cx.clone(), self.shared.clone());
        let session_id = match establisher
            .establish(
                &init_resp.auth_methods,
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
                self.shared.startup.fail(&self.shared.projection, error);
                return None;
            }
        };
        Some((session_id, prompt_capabilities, mcp_servers))
    }
}

pub(super) struct SessionLoop {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

impl SessionLoop {
    pub(super) fn new(cx: ConnectionTo<Agent>, shared: Arc<AcpShared>) -> Self {
        Self { cx, shared }
    }

    pub(super) async fn drive(
        self,
        mcp_servers: AcpMcpServers,
        resume: Option<String>,
        inputs: AcpTransportInputs,
    ) -> Result<(), agent_client_protocol::Error> {
        let AcpTransportInputs {
            mut prompts,
            mut approvals,
            mut configs,
            mut auths,
            mut cancels,
            mut closes,
        } = inputs;
        let initializer = SessionInitializer {
            cx: self.cx.clone(),
            shared: self.shared.clone(),
        };
        let Some((mut session_id, prompt_capabilities, mcp_servers)) = initializer
            .initialize(&mcp_servers, resume, &mut auths, &mut cancels, &mut closes)
            .await
        else {
            return Ok(());
        };
        self.shared
            .startup
            .mark_ready(&self.shared.sid, &self.shared.projection);
        let prompt_dispatch = PromptDispatch::new(self.cx.clone(), self.shared.clone());
        loop {
            tokio::select! {
                biased;
                close = closes.recv() => {
                    if let Some(sid) = &session_id {
                        let _ = self.cx.send_notification(CancelNotification::new(sid.clone()));
                    }
                    let _ = close;
                    break;
                }
                cancel = cancels.recv() => {
                    if cancel.is_none() { break; }
                    self.shared.prompt.cancel_requested.store(true, Ordering::SeqCst);
                    self.shared.pending_perms.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    if let Some(sid) = &session_id {
                        let _ = self.cx.send_notification(CancelNotification::new(sid.clone()));
                    }
                }
                auth = auths.recv() => {
                    if auth.is_none() {
                        break;
                    }
                }
                approval = approvals.recv() => {
                    let Some(a) = approval else {
                        break;
                    };
                    if let Some((_, tx)) = self.shared.pending_perms.lock().unwrap().remove(&a.call_id) {
                        let _ = tx.send(a.decision);
                    }
                }
                config = configs.recv() => {
                    let Some(config) = config else {
                        break;
                    };
                    let sid_cfg = session_id.clone();
                    let dispatch = SessionConfigDispatch::new(self.cx.clone(), self.shared.clone());
                    let _ = self.cx.spawn(async move {
                        dispatch
                            .handle_set_config(
                                sid_cfg.as_ref(),
                                config.request_id,
                                config.config_id,
                                config.value,
                            )
                            .await;
                        Ok(())
                    });
                }
                prompt = prompts.recv() => {
                    let Some(prompt) = prompt else {
                        break;
                    };
                    prompt_dispatch
                        .handle_user_input(
                            &mut session_id,
                            &mcp_servers,
                            &prompt_capabilities,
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
}
