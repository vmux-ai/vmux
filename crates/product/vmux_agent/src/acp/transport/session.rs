#[cfg(test)]
use std::fmt::Display;
use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;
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
use tokio::time::timeout;
use vmux_api::protocol::{AgentRunStatus, AuthenticationMethod, ServiceMessage};

use super::AcpTransportInputs;
use super::mcp::{AcpMcpServers, ResolvedMcpServers};
use super::prompt::{PromptDispatch, SessionConfigDispatch};
use super::protocol::{AcpAgentInfo, AcpConfigStateInput};
use super::shared::{AcpShared, StartupFailure, StartupReady};
use crate::acp::AcpProjectionEvent;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);

struct SessionAuthenticator<'a> {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
    methods: &'a [AuthMethod],
    auths: &'a mut mpsc::UnboundedReceiver<String>,
    cancels: &'a mut mpsc::UnboundedReceiver<()>,
    closes: &'a mut mpsc::UnboundedReceiver<()>,
}

impl<'a> IntoFuture for SessionAuthenticator<'a> {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let emit_status = |pending| {
                let mut items = Vec::new();
                for method in self.methods {
                    items.push(AuthenticationMethod {
                        id: method.id().to_string(),
                        name: method.name().to_string(),
                        description: method.description().unwrap_or_default().to_string(),
                    });
                }
                let _ = self
                    .shared
                    .projection
                    .events
                    .send(AcpProjectionEvent::Status(
                        AgentRunStatus::AuthenticationRequired {
                            methods: items,
                            pending,
                        },
                    ));
            };
            emit_status(false);
            loop {
                let method_id = tokio::select! {
                    biased;
                    _ = self.closes.recv() => return Err("authentication cancelled".into()),
                    _ = self.cancels.recv() => return Err("authentication cancelled".into()),
                    method_id = self.auths.recv() => match method_id {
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
                emit_status(true);
                let request = AuthenticateRequest::new(method_id);
                let conn = self.cx.clone();
                let operation = timeout(
                    Duration::from_secs(300),
                    conn.send_request(request).block_task(),
                );
                tokio::pin!(operation);
                let result = loop {
                    tokio::select! {
                        biased;
                        _ = self.closes.recv() => return Err("authentication cancelled".into()),
                        _ = self.cancels.recv() => return Err("authentication cancelled".into()),
                        auth = self.auths.recv() => match auth {
                            Some(_) => {}
                            None => return Err("authentication cancelled".into()),
                        },
                        result = &mut operation => break result,
                    }
                };
                match result {
                    Ok(Ok(_)) => {
                        let _ = self
                            .shared
                            .projection
                            .events
                            .send(AcpProjectionEvent::Status(AgentRunStatus::Starting));
                        return Ok(());
                    }
                    _ => emit_status(false),
                }
            }
        })
    }
}

struct SessionRequest<'a> {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
    resume: Option<&'a str>,
    servers: &'a [McpServer],
}

impl<'a> IntoFuture for SessionRequest<'a> {
    type Output = Result<(SessionId, AcpConfigStateInput), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if let Some(id) = self.resume {
                let mut request =
                    LoadSessionRequest::new(id.to_string(), PathBuf::from(self.shared.as_ref()));
                request.mcp_servers = self.servers.to_vec();
                let response = self.cx.send_request(request).block_task().await?;
                Ok((
                    SessionId::new(id.to_string()),
                    AcpConfigStateInput {
                        config_options: response.config_options.unwrap_or_default(),
                        modes: response.modes,
                    },
                ))
            } else {
                let mut request = NewSessionRequest::new(PathBuf::from(self.shared.as_ref()));
                request.mcp_servers = self.servers.to_vec();
                let response = self.cx.send_request(request).block_task().await?;
                Ok((
                    response.session_id,
                    AcpConfigStateInput {
                        config_options: response.config_options.unwrap_or_default(),
                        modes: response.modes,
                    },
                ))
            }
        })
    }
}

struct SessionEstablishment<'a> {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
    methods: &'a [AuthMethod],
    resume: Option<String>,
    load_supported: bool,
    servers: &'a [McpServer],
    auths: &'a mut mpsc::UnboundedReceiver<String>,
    cancels: &'a mut mpsc::UnboundedReceiver<()>,
    closes: &'a mut mpsc::UnboundedReceiver<()>,
}

impl<'a> IntoFuture for SessionEstablishment<'a> {
    type Output = Result<SessionId, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if self.resume.is_some() && !self.load_supported {
                return Err("agent does not support resuming saved sessions".into());
            }
            let resume_requested = self.resume.is_some();
            let finish_replay = |loaded| {
                if resume_requested {
                    let _ = self
                        .shared
                        .projection
                        .events
                        .send(AcpProjectionEvent::FinishHistoryReplay { loaded });
                }
            };
            if resume_requested {
                let _ = self
                    .shared
                    .projection
                    .events
                    .send(AcpProjectionEvent::BeginHistoryReplay);
            }
            loop {
                let response = {
                    let operation = timeout(
                        STARTUP_TIMEOUT,
                        SessionRequest {
                            cx: self.cx.clone(),
                            shared: self.shared.clone(),
                            resume: self.resume.as_deref(),
                            servers: self.servers,
                        }
                        .into_future(),
                    );
                    tokio::pin!(operation);
                    tokio::select! {
                        biased;
                        _ = self.closes.recv() => {
                            finish_replay(false);
                            return Err("ACP session startup cancelled".into());
                        }
                        _ = self.cancels.recv() => {
                            finish_replay(false);
                            return Err("ACP session startup cancelled".into());
                        }
                        response = &mut operation => response,
                    }
                };
                match response {
                    Ok(Ok((id, config))) => {
                        let _ = self
                            .shared
                            .projection
                            .events
                            .send(AcpProjectionEvent::ConfigState(config));
                        finish_replay(true);
                        let _ = self
                            .shared
                            .stream_tx
                            .send(ServiceMessage::AcpSessionCreated {
                                sid: self.shared.sid.clone(),
                                acp_session_id: id.to_string(),
                            });
                        return Ok(id);
                    }
                    Ok(Err(error))
                        if error.code == agent_client_protocol::ErrorCode::AuthRequired =>
                    {
                        let auth = SessionAuthenticator {
                            cx: self.cx.clone(),
                            shared: self.shared.clone(),
                            methods: self.methods,
                            auths: self.auths,
                            cancels: self.cancels,
                            closes: self.closes,
                        };
                        if let Err(error) = auth.await {
                            finish_replay(false);
                            return Err(error);
                        }
                    }
                    Ok(Err(error)) => {
                        finish_replay(false);
                        let method = if resume_requested {
                            "session/load"
                        } else {
                            "session/new"
                        };
                        return Err(format!("{method} failed: {error}"));
                    }
                    Err(_) => {
                        finish_replay(false);
                        return Err("ACP session startup timed out".into());
                    }
                }
            }
        })
    }
}

#[cfg(test)]
pub(super) struct SessionEstablisher {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
}

#[cfg(test)]
impl SessionEstablisher {
    pub(super) fn new(cx: ConnectionTo<Agent>, shared: Arc<AcpShared>) -> Self {
        Self { cx, shared }
    }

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
        SessionEstablishment {
            cx: self.cx.clone(),
            shared: self.shared.clone(),
            methods,
            resume,
            load_supported,
            servers,
            auths,
            cancels,
            closes,
        }
        .await
    }

    pub(super) async fn load_requested_session<F, Fut, E>(
        resume: Option<String>,
        load_supported: bool,
        load: F,
    ) -> Result<Option<SessionId>, String>
    where
        F: FnOnce(SessionId) -> Fut,
        Fut: Future<Output = Result<(), E>>,
        E: Display,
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

struct SessionInitializer<'a> {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
    mcp_servers: &'a AcpMcpServers,
    resume: Option<String>,
    auths: &'a mut mpsc::UnboundedReceiver<String>,
    cancels: &'a mut mpsc::UnboundedReceiver<()>,
    closes: &'a mut mpsc::UnboundedReceiver<()>,
}

impl<'a> IntoFuture for SessionInitializer<'a> {
    type Output = Option<(Option<SessionId>, PromptCapabilities, Vec<McpServer>)>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut init = InitializeRequest::new(ProtocolVersion::V1);
            init.client_capabilities.fs.read_text_file = true;
            init.client_capabilities.fs.write_text_file = true;
            init.client_capabilities.terminal = true;
            let operation = timeout(STARTUP_TIMEOUT, self.cx.send_request(init).block_task());
            tokio::pin!(operation);
            let initialized = tokio::select! {
                biased;
                _ = self.closes.recv() => {
                    let () = StartupFailure(
                        &self.shared.startup,
                        &self.shared.projection,
                        "ACP session closed during startup".into(),
                    )
                    .into();
                    return None;
                }
                _ = self.cancels.recv() => {
                    let () = StartupFailure(
                        &self.shared.startup,
                        &self.shared.projection,
                        "ACP session startup cancelled".into(),
                    )
                    .into();
                    return None;
                }
                result = &mut operation => result,
            };
            let init_resp = match initialized {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => {
                    let () = StartupFailure(
                        &self.shared.startup,
                        &self.shared.projection,
                        format!(
                            "agent failed to start: {err}{}",
                            String::from(&self.shared.startup.stderr_tail)
                        ),
                    )
                    .into();
                    return None;
                }
                Err(_) => {
                    let () = StartupFailure(
                        &self.shared.startup,
                        &self.shared.projection,
                        format!(
                            "agent did not start within {}s{}",
                            STARTUP_TIMEOUT.as_secs(),
                            String::from(&self.shared.startup.stderr_tail)
                        ),
                    )
                    .into();
                    return None;
                }
            };
            tracing::info!(target: "acp", sid = %self.shared.sid, "initialize answered");
            let prompt_capabilities = init_resp.agent_capabilities.prompt_capabilities.clone();
            let mcp_servers = Vec::from(ResolvedMcpServers(
                self.mcp_servers,
                &init_resp.agent_capabilities.mcp_capabilities,
            ));
            if let Some(name) = Option::<String>::from(AcpAgentInfo(init_resp.agent_info.as_ref()))
            {
                let _ = self
                    .shared
                    .projection
                    .events
                    .send(AcpProjectionEvent::AgentInfo(name));
            }
            let session_id = match (SessionEstablishment {
                cx: self.cx.clone(),
                shared: self.shared.clone(),
                methods: &init_resp.auth_methods,
                resume: self.resume,
                load_supported: init_resp.agent_capabilities.load_session,
                servers: &mcp_servers,
                auths: self.auths,
                cancels: self.cancels,
                closes: self.closes,
            })
            .await
            {
                Ok(id) => Some(id),
                Err(error) => {
                    let () =
                        StartupFailure(&self.shared.startup, &self.shared.projection, error).into();
                    return None;
                }
            };
            Some((session_id, prompt_capabilities, mcp_servers))
        })
    }
}

pub(super) struct SessionLoop {
    pub(super) cx: ConnectionTo<Agent>,
    pub(super) shared: Arc<AcpShared>,
    pub(super) mcp_servers: AcpMcpServers,
    pub(super) resume: Option<String>,
    pub(super) inputs: AcpTransportInputs,
}

impl IntoFuture for SessionLoop {
    type Output = Result<(), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let AcpTransportInputs {
                mut prompts,
                mut approvals,
                mut configs,
                mut auths,
                mut cancels,
                mut closes,
            } = self.inputs;
            let initializer = SessionInitializer {
                cx: self.cx.clone(),
                shared: self.shared.clone(),
                mcp_servers: &self.mcp_servers,
                resume: self.resume,
                auths: &mut auths,
                cancels: &mut cancels,
                closes: &mut closes,
            };
            let Some((mut session_id, prompt_capabilities, mcp_servers)) = initializer.await else {
                return Ok(());
            };
            let () = StartupReady(
                &self.shared.startup,
                &self.shared.sid,
                &self.shared.projection,
            )
            .into();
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
                        if auth.is_none() { break; }
                    }
                    approval = approvals.recv() => {
                        let Some(a) = approval else { break; };
                        if let Some((_, tx)) = self.shared.pending_perms.lock().unwrap_or_else(|e| e.into_inner()).remove(&a.call_id) {
                            let _ = tx.send(a.decision);
                        }
                    }
                    config = configs.recv() => {
                        let Some(config) = config else { break; };
                        let dispatch = SessionConfigDispatch {
                            cx: self.cx.clone(),
                            shared: self.shared.clone(),
                            session_id: session_id.clone(),
                            request_id: config.request_id,
                            config_id: config.config_id,
                            value: config.value,
                        };
                        let _ = self.cx.spawn(async move {
                            dispatch.await;
                            Ok(())
                        });
                    }
                    prompt = prompts.recv() => {
                        let Some(prompt) = prompt else { break; };
                        session_id = PromptDispatch {
                            cx: self.cx.clone(),
                            shared: self.shared.clone(),
                            session_id,
                            mcp_servers: mcp_servers.clone(),
                            prompt_capabilities: prompt_capabilities.clone(),
                            text: prompt.text,
                            context: prompt.context,
                            attachments: prompt.attachments,
                            preferred_mode: prompt.preferred_mode,
                        }
                        .await?;
                    }
                }
            }
            Ok(())
        })
    }
}
