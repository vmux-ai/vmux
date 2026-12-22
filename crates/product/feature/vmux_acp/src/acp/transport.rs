use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, KillTerminalRequest, ReadTextFileRequest, ReadTextFileResponse,
    ReleaseTerminalRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionNotification,
    TerminalOutputRequest, WaitForTerminalExitRequest, WriteTextFileRequest, WriteTextFileResponse,
};
use agent_client_protocol::{Client, Responder};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision};
use vmux_api::session::RemoteApproval;

pub(crate) use self::mcp::AcpMcpServers;
use self::policy::ToolApprovalPolicy;
pub(crate) use self::protocol::{
    AcpApprovalCommand, AcpConfigCommand, AcpConfigStateInput, AcpProjectionSenders,
    AcpPromptCommand, AcpSelectedConfigInput,
};
use self::protocol::{AcpFsScope, AcpPermissionOptions};
use self::session::SessionLoop;
pub(crate) use self::shared::AcpShared;
use self::terminal::{AcpTerminalController, AcpTerminalLauncher, TerminalCleanupGuard};
use crate::acp::agent_process::AgentProcess;
use crate::acp::projection::ApprovalDetailsQuery;
use crate::platform::{AcpPlatform, Host};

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
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) mcp_servers: AcpMcpServers,
    pub(crate) resume: Option<String>,
    pub(crate) shared: Arc<AcpShared>,
    pub(crate) inputs: AcpTransportInputs,
}

impl AcpTransport {
    pub(crate) async fn run(self) {
        let profile = self.mcp_servers.profile.clone().or_else(|| {
            self.env
                .iter()
                .rev()
                .find(|(key, _)| key == "VMUX_PROFILE")
                .map(|(_, value)| value.clone())
        });
        self.shared.env.set_profile(profile);
        let sidecar_dir = self
            .mcp_servers
            .proxy_command
            .as_deref()
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        self.shared.env.set_sidecar_dir(sidecar_dir);
        let agent_cwd = self.shared.cwd();
        let mut launch = Host::build_acp_command(&self.command, &self.args, self.env, agent_cwd);
        let mut child = match AgentProcess::spawn(&mut launch) {
            Ok(child) => child,
            Err(err) => {
                self.shared
                    .startup
                    .fail(&self.shared.projection, format!("acp spawn failed: {err}"));
                return;
            }
        };
        let stdin = child
            .child
            .stdin
            .take()
            .expect("piped stdin")
            .compat_write();
        let stdout = child.child.stdout.take().expect("piped stdout").compat();
        if let Some(stderr) = child.child.stderr.take() {
            let drain = AcpStderrDrain {
                shared: self.shared.clone(),
            };
            tokio::spawn(drain.drain(stderr));
        }
        let transport = agent_client_protocol::ByteStreams::new(stdin, stdout);
        let _terminal_cleanup = TerminalCleanupGuard(self.shared.clone());
        let connection = AcpClientConnection {
            mcp_servers: self.mcp_servers,
            resume: self.resume,
            shared: self.shared.clone(),
            inputs: self.inputs,
        };
        let result = connection.connect(transport).await;
        if let Err(err) = result {
            if !self.shared.startup.is_ready() {
                self.shared.startup.fail(
                    &self.shared.projection,
                    format!(
                        "acp connection ended: {err}{}",
                        self.shared.startup.stderr_detail()
                    ),
                );
            } else {
                self.shared
                    .projection
                    .status(AgentRunStatus::Errored(format!(
                        "acp connection ended: {err}{}",
                        self.shared.startup.stderr_detail()
                    )));
            }
        }
        AcpTerminalController::new(self.shared.clone())
            .release_all()
            .await;
        child.stop().await;
    }
}

struct AcpClientConnection {
    mcp_servers: AcpMcpServers,
    resume: Option<String>,
    shared: Arc<AcpShared>,
    inputs: AcpTransportInputs,
}

impl AcpClientConnection {
    async fn connect(
        self,
        transport: agent_client_protocol::ByteStreams<
            tokio_util::compat::Compat<tokio::process::ChildStdin>,
            tokio_util::compat::Compat<tokio::process::ChildStdout>,
        >,
    ) -> Result<(), agent_client_protocol::Error> {
        let [perm, update, main, read, write, create, output, wait, kill] =
            std::array::from_fn(|_| self.shared.clone());
        let release = self.shared;
        Client
            .builder()
            .on_receive_request(
                async move |req: RequestPermissionRequest, responder, cx| {
                    let h = AcpPermissionHandler {
                        shared: Arc::clone(&perm),
                    };
                    cx.spawn(async move { h.handle(req, responder).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: ReadTextFileRequest, responder, cx| {
                    let h = AcpFileHandler {
                        shared: Arc::clone(&read),
                    };
                    cx.spawn(async move { h.read_file(req, responder).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: WriteTextFileRequest, responder, cx| {
                    let h = AcpFileHandler {
                        shared: Arc::clone(&write),
                    };
                    cx.spawn(async move { h.write_file(req, responder).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: CreateTerminalRequest, responder, cx| {
                    let l = AcpTerminalLauncher::new(Arc::clone(&create));
                    cx.spawn(async move { AcpFileHandler::reply(responder, l.create(req).await) })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: TerminalOutputRequest, responder, _cx| {
                    let c = AcpTerminalController::new(Arc::clone(&output));
                    AcpFileHandler::reply(responder, c.output(req).await)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: WaitForTerminalExitRequest, responder, cx| {
                    let c = AcpTerminalController::new(Arc::clone(&wait));
                    cx.spawn(
                        async move { AcpFileHandler::reply(responder, c.wait_for_exit(req).await) },
                    )
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: KillTerminalRequest, responder, _cx| {
                    let c = AcpTerminalController::new(Arc::clone(&kill));
                    AcpFileHandler::reply(responder, c.kill(req).await)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: ReleaseTerminalRequest, responder, _cx| {
                    let c = AcpTerminalController::new(Arc::clone(&release));
                    AcpFileHandler::reply(responder, c.release(req).await)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_notification(
                async move |note: SessionNotification, _cx| {
                    update.projection.session_update(note.update);
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .connect_with(transport, async move |cx| {
                SessionLoop::new(cx, main)
                    .drive(self.mcp_servers, self.resume, self.inputs)
                    .await
            })
            .await
    }
}

struct AcpFileHandler {
    shared: Arc<AcpShared>,
}

impl AcpFileHandler {
    fn reply<T: agent_client_protocol::JsonRpcResponse>(
        responder: Responder<T>,
        result: Result<T, String>,
    ) -> Result<(), agent_client_protocol::Error> {
        match result {
            Ok(resp) => responder.respond(resp),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }

    async fn read_file(
        &self,
        req: ReadTextFileRequest,
        responder: Responder<ReadTextFileResponse>,
    ) -> Result<(), agent_client_protocol::Error> {
        let scope = AcpFsScope {
            cwd: self.shared.cwd(),
        };
        let result = tokio::task::spawn_blocking(move || scope.read(&req))
            .await
            .map_err(|error| format!("read task failed: {error}"))
            .and_then(|inner| inner);
        match result {
            Ok(content) => responder.respond(ReadTextFileResponse::new(content)),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }

    async fn write_file(
        &self,
        req: WriteTextFileRequest,
        responder: Responder<WriteTextFileResponse>,
    ) -> Result<(), agent_client_protocol::Error> {
        let scope = AcpFsScope {
            cwd: self.shared.cwd(),
        };
        let result = tokio::task::spawn_blocking(move || scope.write(&req))
            .await
            .map_err(|error| format!("write task failed: {error}"))
            .and_then(|inner| inner);
        match result {
            Ok(()) => responder.respond(WriteTextFileResponse::new()),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }
}

struct AcpPermissionHandler {
    shared: Arc<AcpShared>,
}

impl AcpPermissionHandler {
    async fn handle(
        &self,
        req: RequestPermissionRequest,
        responder: Responder<RequestPermissionResponse>,
    ) -> Result<(), agent_client_protocol::Error> {
        let call_id = req.tool_call.tool_call_id.to_string();
        let Some((name, args_json)) = self.resolve_approval_details(&req).await else {
            tracing::warn!(
                target: "acp",
                sid = %self.shared.sid,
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
        if policy.is_auto_allowed() {
            let outcome = match AcpPermissionOptions(&req.options).select(ApprovalDecision::Allow) {
                Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                None => RequestPermissionOutcome::Cancelled,
            };
            return responder.respond(RequestPermissionResponse::new(outcome));
        }
        let (tx, rx) = oneshot::channel();
        let token = self.shared.next_perm_token.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = self
                .shared
                .pending_perms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if self.shared.prompt.cancel_requested.load(Ordering::SeqCst) {
                return responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ));
            }
            pending.insert(call_id.clone(), (token, tx));
        }
        let _guard = PendingApprovalGuard {
            shared: Arc::clone(&self.shared),
            call_id: Some(call_id.clone()),
            token,
        };
        self.shared.projection.approval_requested(RemoteApproval {
            call_id: call_id.clone(),
            name,
            args: vmux_api::json::JsonValue::parse_or_string(&args_json),
        });
        let decision = rx.await.ok();
        drop(_guard);
        let outcome = match decision.and_then(|d| AcpPermissionOptions(&req.options).select(d)) {
            Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
            None => RequestPermissionOutcome::Cancelled,
        };
        responder.respond(RequestPermissionResponse::new(outcome))
    }

    async fn resolve_approval_details(
        &self,
        request: &RequestPermissionRequest,
    ) -> Option<(String, String)> {
        let deadline = tokio::time::Instant::now() + APPROVAL_DETAILS_WAIT;
        let mut updates = self.shared.projector_updates.subscribe();
        let query = ApprovalDetailsQuery::from_request(request);
        let fallback = query.fallback_if_identified();
        loop {
            let (response, receiver) = oneshot::channel();
            self.shared
                .projection
                .approval_details(query.clone(), response);
            match tokio::time::timeout_at(deadline, receiver).await {
                Ok(Ok(Some(details))) => return Some(details),
                Ok(Ok(None)) => {}
                _ => return fallback,
            }
            if tokio::time::timeout_at(deadline, updates.changed())
                .await
                .is_err()
            {
                return fallback;
            }
        }
    }
}

struct AcpStderrDrain {
    shared: Arc<AcpShared>,
}

impl AcpStderrDrain {
    async fn drain(self, stderr: tokio::process::ChildStderr) {
        const MAX_LINE_BYTES: u64 = 64 * 1024;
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
                    self.shared.startup.stderr_tail.push(line);
                }
                Err(_) => break,
            }
        }
        self.shared.startup.report_exit(&self.shared.projection);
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
                self.shared.projection.approval_resolved(call_id);
            }
        }
    }
}

#[cfg(test)]
mod tests;
