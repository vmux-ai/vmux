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

impl AcpDriver {
    async fn request_session(
        &self,
        shared: &AcpShared,
        connection: &ConnectionTo<Agent>,
        resume: Option<&str>,
        servers: &[McpServer],
    ) -> Result<(SessionId, AcpConfigStateInput), agent_client_protocol::Error> {
        if let Some(id) = resume {
            let mut request = LoadSessionRequest::new(id.to_string(), shared.cwd());
            request.mcp_servers = servers.to_vec();
            let response = connection.send_request(request).block_task().await?;
            Ok((
                SessionId::new(id.to_string()),
                AcpConfigStateInput {
                    config_options: response.config_options.unwrap_or_default(),
                    modes: response.modes,
                },
            ))
        } else {
            let mut request = NewSessionRequest::new(shared.cwd());
            request.mcp_servers = servers.to_vec();
            let response = connection.send_request(request).block_task().await?;
            Ok((
                response.session_id,
                AcpConfigStateInput {
                    config_options: response.config_options.unwrap_or_default(),
                    modes: response.modes,
                },
            ))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn establish_session(
        &self,
        shared: &Arc<AcpShared>,
        connection: &ConnectionTo<Agent>,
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
            shared.projection.begin_history_replay();
        }
        loop {
            let response = {
                let operation = tokio::time::timeout(
                    AcpDriver::STARTUP_TIMEOUT,
                    self.request_session(shared, connection, resume.as_deref(), servers),
                );
                tokio::pin!(operation);
                tokio::select! {
                    biased;
                    _ = closes.recv() => {
                        if resume_requested {
                            shared.projection.finish_history_replay(false);
                        }
                        return Err("ACP session startup cancelled".into());
                    }
                    _ = cancels.recv() => {
                        if resume_requested {
                            shared.projection.finish_history_replay(false);
                        }
                        return Err("ACP session startup cancelled".into());
                    }
                    response = &mut operation => response,
                }
            };
            match response {
                Ok(Ok((id, config))) => {
                    shared.projection.config_state(config);
                    if resume_requested {
                        shared.projection.finish_history_replay(true);
                    }
                    shared.emit(ServiceMessage::AcpSessionCreated {
                        sid: shared.sid.clone(),
                        acp_session_id: id.to_string(),
                    });
                    return Ok(id);
                }
                Ok(Err(error)) if error.code == agent_client_protocol::ErrorCode::AuthRequired => {
                    if let Err(error) = self
                        .authenticate_session(shared, connection, methods, auths, cancels, closes)
                        .await
                    {
                        if resume_requested {
                            shared.projection.finish_history_replay(false);
                        }
                        return Err(error);
                    }
                }
                Ok(Err(error)) => {
                    if resume_requested {
                        shared.projection.finish_history_replay(false);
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
                        shared.projection.finish_history_replay(false);
                    }
                    return Err("ACP session startup timed out".into());
                }
            }
        }
    }

    fn auth_status(&self, shared: &AcpShared, methods: &[AuthMethod], pending: bool) {
        let mut items = Vec::new();
        for method in methods {
            items.push(AuthenticationMethod {
                id: method.id().to_string(),
                name: method.name().to_string(),
                description: method.description().unwrap_or_default().to_string(),
            });
        }
        shared
            .projection
            .status(AgentRunStatus::AuthenticationRequired {
                methods: Box::new(items),
                pending,
            });
    }

    async fn authenticate_session(
        &self,
        shared: &AcpShared,
        connection: &ConnectionTo<Agent>,
        methods: &[AuthMethod],
        auths: &mut mpsc::UnboundedReceiver<String>,
        cancels: &mut mpsc::UnboundedReceiver<()>,
        closes: &mut mpsc::UnboundedReceiver<()>,
    ) -> Result<(), String> {
        self.auth_status(shared, methods, false);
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
            self.auth_status(shared, methods, true);
            let request = AuthenticateRequest::new(method_id);
            let conn = connection.clone();
            let operation = tokio::time::timeout(
                std::time::Duration::from_secs(300),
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
                    shared.projection.status(AgentRunStatus::Starting);
                    return Ok(());
                }
                _ => self.auth_status(shared, methods, false),
            }
        }
    }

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
                    for (_id, (_token, tx)) in shared.pending_perms.lock().unwrap().drain() {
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
                    if let Some((_token, tx)) =
                        shared.pending_perms.lock().unwrap().remove(&approval.call_id)
                    {
                        let _ = tx.send(approval.decision);
                    }
                }
                config = configs.recv() => {
                    let Some(config) = config else {
                        break;
                    };
                    let cx_cfg = cx.clone();
                    let sid_cfg = session_id.clone();
                    let shared_cfg = shared.clone();
                    let _ = cx.spawn(async move {
                        Self::handle_set_config(
                            &cx_cfg,
                            sid_cfg.as_ref(),
                            &shared_cfg,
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
            _ = closes.recv() => {
                shared.fail_startup("ACP session closed during startup".into());
                return None;
            }
            _ = cancels.recv() => {
                shared.fail_startup("ACP session startup cancelled".into());
                return None;
            }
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
        let session_id = match AcpDriver
            .establish_session(
                shared,
                cx,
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
