use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::schema::v1::{
    CancelNotification, InitializeRequest, LoadSessionRequest, McpServer, NewSessionRequest,
    PromptCapabilities, SessionId,
};
use agent_client_protocol::{Agent, ConnectionTo};
use tokio::sync::mpsc;
use vmux_api::protocol::{ApprovalDecision, ServiceMessage};

use super::AcpDriver;
use super::mcp::AcpMcpServers;
use super::protocol::{
    AcpAgentInfo, AcpApprovalCommand, AcpConfigCommand, AcpConfigStateInput, AcpPromptCommand,
};
use super::shared::AcpShared;

impl AcpDriver {
    #[allow(clippy::type_complexity)]
    pub(super) async fn drive_session(
        cx: ConnectionTo<Agent>,
        mcp_servers: AcpMcpServers,
        resume: Option<String>,
        shared: Arc<AcpShared>,
        inputs: (
            mpsc::UnboundedReceiver<AcpPromptCommand>,
            mpsc::UnboundedReceiver<AcpApprovalCommand>,
            mpsc::UnboundedReceiver<AcpConfigCommand>,
            mpsc::UnboundedReceiver<()>,
            mpsc::UnboundedReceiver<()>,
        ),
    ) -> Result<(), agent_client_protocol::Error> {
        let (mut prompts, mut approvals, mut configs, mut cancels, mut closes) = inputs;
        let Some((mut session_id, prompt_capabilities, mcp_servers)) =
            Self::initialize_session(&cx, &mcp_servers, resume, &shared).await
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
    ) -> Option<(Option<SessionId>, PromptCapabilities, Vec<McpServer>)> {
        let mut init = InitializeRequest::new(ProtocolVersion::V1);
        init.client_capabilities.fs.read_text_file = true;
        init.client_capabilities.fs.write_text_file = true;
        init.client_capabilities.terminal = true;
        let init_resp = match tokio::time::timeout(
            AcpDriver::STARTUP_TIMEOUT,
            cx.send_request(init).block_task(),
        )
        .await
        {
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
        let session_id = Self::load_or_create_session(
            cx,
            resume,
            init_resp.agent_capabilities.load_session,
            &mcp_servers,
            shared,
        )
        .await?;
        Some((session_id, prompt_capabilities, mcp_servers))
    }

    async fn load_or_create_session(
        cx: &ConnectionTo<Agent>,
        resume: Option<String>,
        load_supported: bool,
        mcp_servers: &[McpServer],
        shared: &Arc<AcpShared>,
    ) -> Option<Option<SessionId>> {
        let resume_requested = resume.is_some();
        if resume_requested {
            shared.projection.begin_history_replay();
        }
        let loaded_session = AcpDriver
            .load_requested_session(resume, load_supported, |sid| {
                let mut load = LoadSessionRequest::new(sid, shared.cwd());
                load.mcp_servers = mcp_servers.to_vec();
                let shared = shared.clone();
                let cx = cx.clone();
                async move {
                    let answered = tokio::time::timeout(
                        AcpDriver::STARTUP_TIMEOUT,
                        cx.send_request(load).block_task(),
                    )
                    .await;
                    let Ok(loaded) = answered else {
                        tracing::warn!(
                            target: "acp",
                            "session/load did not answer within {}s",
                            AcpDriver::STARTUP_TIMEOUT.as_secs()
                        );
                        return Err("session/load timed out".to_string());
                    };
                    let response = loaded.map_err(|err| err.to_string())?;
                    let config_options = response.config_options.as_deref().unwrap_or_default();
                    shared.projection.config_state(AcpConfigStateInput {
                        config_options: config_options.to_vec(),
                        modes: response.modes.clone(),
                    });
                    Ok(())
                }
            })
            .await;
        let mut session_id = match loaded_session {
            Ok(session_id) => session_id,
            Err(error) => {
                tracing::warn!(target: "acp", sid = %shared.sid, %error, "session resume failed");
                if resume_requested {
                    shared.projection.finish_history_replay(false);
                }
                shared.fail_startup(error);
                return None;
            }
        };
        if resume_requested {
            shared
                .projection
                .finish_history_replay(session_id.is_some());
        }
        if let Some(sid) = &session_id {
            shared.emit(ServiceMessage::AcpSessionCreated {
                sid: shared.sid.clone(),
                acp_session_id: sid.to_string(),
            });
            return Some(session_id);
        }
        Self::create_initial_session(cx, &mut session_id, mcp_servers, shared).await
    }

    async fn create_initial_session(
        cx: &ConnectionTo<Agent>,
        session_id: &mut Option<SessionId>,
        mcp_servers: &[McpServer],
        shared: &Arc<AcpShared>,
    ) -> Option<Option<SessionId>> {
        let ensured = AcpDriver
            .ensure_session(session_id, || {
                let mut new_session = NewSessionRequest::new(shared.cwd());
                new_session.mcp_servers = mcp_servers.to_vec();
                let shared = shared.clone();
                let cx = cx.clone();
                async move {
                    match tokio::time::timeout(
                        AcpDriver::STARTUP_TIMEOUT,
                        cx.send_request(new_session).block_task(),
                    )
                    .await
                    {
                        Ok(Ok(response)) => {
                            let config_options =
                                response.config_options.as_deref().unwrap_or_default();
                            shared.projection.config_state(AcpConfigStateInput {
                                config_options: config_options.to_vec(),
                                modes: response.modes.clone(),
                            });
                            Ok(response.session_id)
                        }
                        Ok(Err(err)) => Err(err.to_string()),
                        Err(_) => Err(format!(
                            "no answer within {}s{}",
                            AcpDriver::STARTUP_TIMEOUT.as_secs(),
                            shared.stderr_detail()
                        )),
                    }
                }
            })
            .await;
        match ensured {
            Ok((sid, created)) => {
                if created {
                    shared.emit(ServiceMessage::AcpSessionCreated {
                        sid: shared.sid.clone(),
                        acp_session_id: sid.to_string(),
                    });
                }
                Some(session_id.clone())
            }
            Err(err) => {
                shared.fail_startup(format!("acp session/new failed: {err}"));
                None
            }
        }
    }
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
