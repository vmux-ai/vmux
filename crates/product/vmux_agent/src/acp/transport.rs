use std::array;
use std::future::{Future, IntoFuture};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, KillTerminalRequest, PermissionOptionId, ReadTextFileRequest,
    ReadTextFileResponse, ReleaseTerminalRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionNotification, TerminalOutputRequest, WaitForTerminalExitRequest, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::{Client, JsonRpcResponse, Responder};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task;
use tokio::time::{Instant as TokioInstant, timeout_at};
use tokio_util::compat::{Compat, TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vmux_api::json::JsonValue;
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision};
use vmux_api::session::RemoteApproval;

pub(crate) use self::mcp::AcpMcpServers;
use self::policy::ToolApprovalPolicy;
pub(crate) use self::protocol::{
    AcpApprovalCommand, AcpConfigCommand, AcpConfigStateInput, AcpProjectionSenders,
    AcpPromptCommand, AcpSelectedConfigInput,
};
use self::protocol::{
    AcpFsScope, AcpPermissionSelection, AcpReadTextFile, AcpStderrTail, AcpWriteTextFile,
};
use self::session::SessionLoop;
pub(crate) use self::shared::AcpShared;
use self::shared::{StartupExit, StartupFailure};
use self::terminal::{
    CreateTerminal, KillTerminal, ReleaseAllTerminals, ReleaseTerminal, TerminalCleanupGuard,
    TerminalOutput, WaitTerminalExit,
};
use crate::acp::AcpProjectionEvent;
use crate::acp::agent_process::AgentProcess;
use crate::acp::projection::{ApprovalDetailsQuery, ApprovalDetailsRequest};

mod mcp;
mod policy;
mod prompt;
mod protocol;
pub(crate) mod sandbox;
mod session;
mod shared;
mod terminal;
pub(crate) mod workspace;

const APPROVAL_DETAILS_WAIT: Duration = Duration::from_millis(250);

pub(crate) struct AcpTransportInputs {
    pub(crate) prompts: mpsc::UnboundedReceiver<AcpPromptCommand>,
    pub(crate) approvals: mpsc::UnboundedReceiver<AcpApprovalCommand>,
    pub(crate) configs: mpsc::UnboundedReceiver<AcpConfigCommand>,
    pub(crate) auths: mpsc::UnboundedReceiver<String>,
    pub(crate) cancels: mpsc::UnboundedReceiver<()>,
    pub(crate) closes: mpsc::UnboundedReceiver<()>,
}

pub(crate) struct AcpTransport {
    pub(crate) launch: Command,
    pub(crate) profile: Option<String>,
    pub(crate) mcp_servers: AcpMcpServers,
    pub(crate) resume: Option<String>,
    pub(crate) shared: Arc<AcpShared>,
    pub(crate) inputs: AcpTransportInputs,
}

impl IntoFuture for AcpTransport {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let env = &self.shared.env;
            *env.profile.lock().unwrap_or_else(PoisonError::into_inner) = self.profile;
            let sidecar_dir = self
                .mcp_servers
                .proxy_command
                .as_deref()
                .map(Path::new)
                .filter(|path| path.is_absolute())
                .and_then(Path::parent)
                .map(Path::to_path_buf);
            *env.sidecar_dir
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = sidecar_dir;
            let mut child = match AgentProcess::try_from(&mut self.launch) {
                Ok(child) => child,
                Err(err) => {
                    let msg = format!("acp spawn failed: {err}");
                    let () =
                        StartupFailure(&self.shared.startup, &self.shared.projection, msg).into();
                    return;
                }
            };
            let (Some(stdin), Some(stdout)) = (child.child.stdin.take(), child.child.stdout.take())
            else {
                let msg = "acp spawn missing piped stdio".to_string();
                let () = StartupFailure(&self.shared.startup, &self.shared.projection, msg).into();
                let _ = <()>::try_from(&child.group);
                let _ = child.child.kill().await;
                return;
            };
            let stdin = stdin.compat_write();
            let stdout = stdout.compat();
            if let Some(stderr) = child.child.stderr.take() {
                tokio::spawn(AcpStderrDrain(self.shared.clone(), stderr).into_future());
            }
            let transport = agent_client_protocol::ByteStreams::new(stdin, stdout);
            let _terminal_cleanup = TerminalCleanupGuard(self.shared.clone());
            let result = AcpClientConnection {
                mcp_servers: self.mcp_servers,
                resume: self.resume,
                shared: self.shared.clone(),
                inputs: self.inputs,
                transport,
            }
            .await;
            if let Err(err) = result {
                let message = format!(
                    "acp connection ended: {err}{}",
                    String::from(&self.shared.startup.stderr_tail)
                );
                if !bool::from(&self.shared.startup) {
                    let () = StartupFailure(&self.shared.startup, &self.shared.projection, message)
                        .into();
                } else {
                    let _ = self
                        .shared
                        .projection
                        .events
                        .send(AcpProjectionEvent::Status(AgentRunStatus::Errored(message)));
                }
            }
            ReleaseAllTerminals(self.shared.clone()).await;
            let _ = <()>::try_from(&child.group);
            let _ = child.child.kill().await;
        })
    }
}

struct AcpClientConnection {
    mcp_servers: AcpMcpServers,
    resume: Option<String>,
    shared: Arc<AcpShared>,
    inputs: AcpTransportInputs,
    transport: agent_client_protocol::ByteStreams<Compat<ChildStdin>, Compat<ChildStdout>>,
}

impl IntoFuture for AcpClientConnection {
    type Output = Result<(), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let [perm, update, main, read, write, create, output, wait, kill] =
                array::from_fn(|_| self.shared.clone());
            let release = self.shared;
            Client
                .builder()
                .on_receive_request(
                    async move |req: RequestPermissionRequest, responder, cx| {
                        cx.spawn(
                            AcpPermissionRequestHandler(Arc::clone(&perm), req, responder)
                                .into_future(),
                        )
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: ReadTextFileRequest, responder, cx| {
                        cx.spawn(AcpFileRead(Arc::clone(&read), req, responder).into_future())
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: WriteTextFileRequest, responder, cx| {
                        cx.spawn(AcpFileWrite(Arc::clone(&write), req, responder).into_future())
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: CreateTerminalRequest, responder, cx| {
                        let shared = Arc::clone(&create);
                        cx.spawn(async move {
                            <()>::try_from(AcpReply(
                                responder,
                                CreateTerminal { shared, req }.await,
                            ))
                        })
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: TerminalOutputRequest, responder, _cx| {
                        let shared = Arc::clone(&output);
                        <()>::try_from(AcpReply(responder, TerminalOutput { shared, req }.await))
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: WaitForTerminalExitRequest, responder, cx| {
                        let shared = Arc::clone(&wait);
                        cx.spawn(async move {
                            <()>::try_from(AcpReply(
                                responder,
                                WaitTerminalExit { shared, req }.await,
                            ))
                        })
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: KillTerminalRequest, responder, _cx| {
                        let shared = Arc::clone(&kill);
                        <()>::try_from(AcpReply(responder, KillTerminal { shared, req }.await))
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: ReleaseTerminalRequest, responder, _cx| {
                        let shared = Arc::clone(&release);
                        <()>::try_from(AcpReply(responder, ReleaseTerminal { shared, req }.await))
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_notification(
                    async move |note: SessionNotification, _cx| {
                        let _ = update
                            .projection
                            .events
                            .send(AcpProjectionEvent::SessionUpdate(Box::new(note.update)));
                        Ok(())
                    },
                    agent_client_protocol::on_receive_notification!(),
                )
                .connect_with(self.transport, async move |cx| {
                    SessionLoop {
                        cx,
                        shared: main,
                        mcp_servers: self.mcp_servers,
                        resume: self.resume,
                        inputs: self.inputs,
                    }
                    .await
                })
                .await
        })
    }
}

struct AcpReply<T: JsonRpcResponse>(Responder<T>, Result<T, String>);

impl<T: JsonRpcResponse> TryFrom<AcpReply<T>> for () {
    type Error = agent_client_protocol::Error;

    fn try_from(AcpReply(responder, result): AcpReply<T>) -> Result<Self, Self::Error> {
        match result {
            Ok(resp) => responder.respond(resp),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }
}

struct AcpFileRead(
    Arc<AcpShared>,
    ReadTextFileRequest,
    Responder<ReadTextFileResponse>,
);

impl IntoFuture for AcpFileRead {
    type Output = Result<(), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self(shared, req, responder) = self;
            let scope = AcpFsScope {
                cwd: PathBuf::from(shared.as_ref()),
            };
            let result =
                task::spawn_blocking(move || String::try_from(AcpReadTextFile(&scope, &req)))
                    .await
                    .map_err(|error| format!("read task failed: {error}"))
                    .and_then(|inner| inner)
                    .map(ReadTextFileResponse::new);
            <()>::try_from(AcpReply(responder, result))
        })
    }
}

struct AcpFileWrite(
    Arc<AcpShared>,
    WriteTextFileRequest,
    Responder<WriteTextFileResponse>,
);

impl IntoFuture for AcpFileWrite {
    type Output = Result<(), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self(shared, req, responder) = self;
            let scope = AcpFsScope {
                cwd: PathBuf::from(shared.as_ref()),
            };
            let result =
                task::spawn_blocking(move || <()>::try_from(AcpWriteTextFile(&scope, &req)))
                    .await
                    .map_err(|error| format!("write task failed: {error}"))
                    .and_then(|inner| inner)
                    .map(|()| WriteTextFileResponse::new());
            <()>::try_from(AcpReply(responder, result))
        })
    }
}

#[cfg(test)]
struct AcpPermissionHandler {
    shared: Arc<AcpShared>,
}

#[cfg(test)]
impl AcpPermissionHandler {
    async fn resolve_approval_details(
        &self,
        request: &RequestPermissionRequest,
    ) -> Option<(String, String)> {
        ApprovalDetailsLookup(&self.shared, request).await
    }
}

struct AcpPermissionRequestHandler(
    Arc<AcpShared>,
    RequestPermissionRequest,
    Responder<RequestPermissionResponse>,
);

impl IntoFuture for AcpPermissionRequestHandler {
    type Output = Result<(), agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self(shared, req, responder) = self;
            let call_id = req.tool_call.tool_call_id.to_string();
            let Some((name, args_json)) = ApprovalDetailsLookup(&shared, &req).await else {
                tracing::warn!(
                    target: "acp",
                    sid = %shared.sid,
                    call_id = %call_id,
                    "ACP permission request omitted tool identity; cancelling"
                );
                return responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ));
            };
            let policy = ToolApprovalPolicy {
                tool_name: &name,
                args_json: &args_json,
            };
            if bool::from(&policy) {
                let outcome = Option::<PermissionOptionId>::from(AcpPermissionSelection(
                    &req.options,
                    ApprovalDecision::Allow,
                ))
                .map_or(RequestPermissionOutcome::Cancelled, |id| {
                    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id))
                });
                return responder.respond(RequestPermissionResponse::new(outcome));
            }
            let (tx, rx) = oneshot::channel();
            let token = shared.next_perm_token.fetch_add(1, Ordering::Relaxed);
            {
                let mut pending = shared
                    .pending_perms
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if shared.prompt.cancel_requested.load(Ordering::SeqCst) {
                    return responder.respond(RequestPermissionResponse::new(
                        RequestPermissionOutcome::Cancelled,
                    ));
                }
                pending.insert(call_id.clone(), (token, tx));
            }
            let _guard = PendingApprovalGuard {
                shared: Arc::clone(&shared),
                call_id: Some(call_id.clone()),
                token,
            };
            let _ = shared
                .projection
                .events
                .send(AcpProjectionEvent::ApprovalRequested(RemoteApproval {
                    call_id: call_id.clone(),
                    name,
                    args: JsonValue::from(args_json.as_str()),
                }));
            let decision = rx.await.ok();
            drop(_guard);
            let outcome = decision
                .and_then(|d| {
                    Option::<PermissionOptionId>::from(AcpPermissionSelection(&req.options, d))
                })
                .map_or(RequestPermissionOutcome::Cancelled, |id| {
                    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id))
                });
            responder.respond(RequestPermissionResponse::new(outcome))
        })
    }
}

struct ApprovalDetailsLookup<'a>(&'a Arc<AcpShared>, &'a RequestPermissionRequest);

impl<'a> IntoFuture for ApprovalDetailsLookup<'a> {
    type Output = Option<(String, String)>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self(shared, request) = self;
            let deadline = TokioInstant::now() + APPROVAL_DETAILS_WAIT;
            let mut updates = shared.projector_updates.subscribe();
            let query = ApprovalDetailsQuery::from(request);
            let fallback = Option::<(String, String)>::from(&query);
            loop {
                let (response, receiver) = oneshot::channel();
                let _ = shared
                    .projection
                    .events
                    .send(AcpProjectionEvent::ApprovalDetails(
                        ApprovalDetailsRequest {
                            query: query.clone(),
                            response,
                        },
                    ));
                match timeout_at(deadline, receiver).await {
                    Ok(Ok(Some(details))) => return Some(details),
                    Ok(Ok(None)) => {}
                    _ => return fallback,
                }
                if timeout_at(deadline, updates.changed()).await.is_err() {
                    return fallback;
                }
            }
        })
    }
}

struct AcpStderrDrain(Arc<AcpShared>, ChildStderr);

impl IntoFuture for AcpStderrDrain {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            const MAX_LINE_BYTES: u64 = 64 * 1024;
            let Self(shared, stderr) = self;
            let mut reader = BufReader::new(stderr);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                match (&mut reader)
                    .take(MAX_LINE_BYTES)
                    .read_until(b'\n', &mut raw)
                    .await
                {
                    Ok(0) => break,
                    Ok(_) => {
                        while matches!(raw.last(), Some(b'\n' | b'\r')) {
                            raw.pop();
                        }
                        let line = String::from_utf8_lossy(&raw).into_owned();
                        tracing::warn!(target: "acp", "{line}");
                        let mut tail = shared
                            .startup
                            .stderr_tail
                            .0
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if tail.len() >= AcpStderrTail::CAPACITY {
                            tail.pop_front();
                        }
                        tail.push_back(line);
                    }
                    Err(_) => break,
                }
            }
            let () = StartupExit(&shared.startup, &shared.projection).into();
        })
    }
}

struct PendingApprovalGuard {
    shared: Arc<AcpShared>,
    call_id: Option<String>,
    token: u64,
}

impl Drop for PendingApprovalGuard {
    fn drop(&mut self) {
        if let Some(call_id) = self.call_id.take() {
            let mut pending = self
                .shared
                .pending_perms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let still_ours = pending
                .get(&call_id)
                .is_none_or(|(token, _)| *token == self.token);
            if still_ours {
                pending.remove(&call_id);
                drop(pending);
                let _ = self
                    .shared
                    .projection
                    .events
                    .send(AcpProjectionEvent::ApprovalResolved(call_id));
            }
        }
    }
}

#[cfg(test)]
mod tests;
