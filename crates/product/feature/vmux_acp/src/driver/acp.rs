use std::process::Stdio;
use std::sync::Arc;

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, CreateTerminalResponse, KillTerminalRequest, KillTerminalResponse,
    ReadTextFileRequest, ReadTextFileResponse, ReleaseTerminalRequest, ReleaseTerminalResponse,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    SelectedPermissionOutcome, SessionNotification, TerminalOutputRequest, TerminalOutputResponse,
    WaitForTerminalExitRequest, WaitForTerminalExitResponse, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::{Client, Responder};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision};
use vmux_api::session::RemoteApproval;

pub(crate) use self::mcp::AcpMcpServers;
pub(crate) use self::protocol::{
    AcpApprovalCommand, AcpConfigCommand, AcpConfigStateInput, AcpProjectionSenders,
    AcpPromptCommand, AcpSelectedConfigInput,
};
use self::protocol::{AcpFsScope, AcpPermissionOptions, SafeVmuxCli};
pub(crate) use self::shared::AcpShared;
use self::terminal::TerminalCleanupGuard;
use crate::acp::agent_process::AgentProcess;
use crate::acp::projection::ApprovalDetailsQuery;

mod mcp;
mod prompt;
mod protocol;
mod sandbox;
mod session;
mod shared;
mod terminal;
pub(crate) mod workspace;

pub(crate) struct AcpDriverInputs {
    pub(crate) prompts: mpsc::UnboundedReceiver<AcpPromptCommand>,
    pub(crate) approvals: mpsc::UnboundedReceiver<AcpApprovalCommand>,
    pub(crate) configs: mpsc::UnboundedReceiver<AcpConfigCommand>,
    pub(crate) auths: mpsc::UnboundedReceiver<String>,
    pub(crate) cancels: mpsc::UnboundedReceiver<()>,
    pub(crate) closes: mpsc::UnboundedReceiver<()>,
}
pub(crate) struct AcpDriver;

impl AcpDriver {
    const PROMPT_MEDIA_FILE_LIMIT: u64 = 8 * 1024 * 1024;
    const PROMPT_MEDIA_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
    const APPROVAL_DETAILS_WAIT: std::time::Duration = std::time::Duration::from_millis(250);
    const STARTUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
    const TERMINAL_COLS: u16 = 80;
    const TERMINAL_ROWS: u16 = 24;

    fn is_permissionless_tool(name: &str) -> bool {
        let normalized = name.trim().to_ascii_lowercase();
        let parts = normalized
            .split(|character: char| {
                character.is_ascii_whitespace() || matches!(character, '-' | '.' | ':' | '_')
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        matches!(
            parts.as_slice(),
            ["request", "user", "choice"] | ["list" | "outline" | "search" | "read", "knowledge"]
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn run(
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        mcp_servers: AcpMcpServers,
        resume: Option<String>,
        shared: Arc<AcpShared>,
        inputs: AcpDriverInputs,
    ) {
        let profile = mcp_servers.profile.clone().or_else(|| {
            env.iter()
                .rev()
                .find(|(key, _)| key == "VMUX_PROFILE")
                .map(|(_, value)| value.clone())
        });
        shared.set_profile(profile);
        let sidecar_dir = mcp_servers
            .proxy_command
            .as_deref()
            .map(std::path::Path::new)
            .filter(|path| path.is_absolute())
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf);
        shared.set_sidecar_dir(sidecar_dir);
        let agent_cwd = shared.cwd();
        let mut launch = Command::new(&command);
        vmux_process::LoginShellEnvironment::apply_isolation(launch.as_std_mut());
        launch
            .args(&args)
            .envs(env)
            .current_dir(agent_cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        vmux_process::LoginShellEnvironment::protect_isolated_configuration(launch.as_std_mut());
        let mut child = match AgentProcess::spawn(&mut launch) {
            Ok(child) => child,
            Err(err) => {
                shared.fail_startup(format!("acp spawn failed: {err}"));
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
            tokio::spawn(Self::drain_stderr(stderr, shared.clone()));
        }
        let transport = agent_client_protocol::ByteStreams::new(stdin, stdout);
        let _terminal_cleanup = TerminalCleanupGuard(shared.clone());
        let result = Self::connect(transport, mcp_servers, resume, shared.clone(), inputs).await;
        if let Err(err) = result {
            if !shared.startup_ready() {
                shared.fail_startup(format!(
                    "acp connection ended: {err}{}",
                    shared.stderr_detail()
                ));
            } else {
                shared.projection.status(AgentRunStatus::Errored(format!(
                    "acp connection ended: {err}{}",
                    shared.stderr_detail()
                )));
            }
        }
        Self::release_all_terminals(&shared).await;
        child.stop().await;
    }

    async fn connect(
        transport: agent_client_protocol::ByteStreams<
            tokio_util::compat::Compat<tokio::process::ChildStdin>,
            tokio_util::compat::Compat<tokio::process::ChildStdout>,
        >,
        mcp_servers: AcpMcpServers,
        resume: Option<String>,
        shared: Arc<AcpShared>,
        inputs: AcpDriverInputs,
    ) -> Result<(), agent_client_protocol::Error> {
        let [perm, update, main, read, write, create, output, wait, kill] =
            std::array::from_fn(|_| shared.clone());
        let release = shared;
        Client
            .builder()
            .on_receive_request(
                async move |req: RequestPermissionRequest,
                            responder: Responder<RequestPermissionResponse>,
                            cx| {
                    let perm = Arc::clone(&perm);
                    cx.spawn(async move { Self::handle_permission(req, responder, &perm).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: ReadTextFileRequest,
                            responder: Responder<ReadTextFileResponse>,
                            cx| {
                    let read = Arc::clone(&read);
                    cx.spawn(async move { Self::handle_read_file(req, responder, &read).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: WriteTextFileRequest,
                            responder: Responder<WriteTextFileResponse>,
                            cx| {
                    let write = Arc::clone(&write);
                    cx.spawn(async move { Self::handle_write_file(req, responder, &write).await })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: CreateTerminalRequest,
                            responder: Responder<CreateTerminalResponse>,
                            cx| {
                    let create = Arc::clone(&create);
                    cx.spawn(async move {
                        AcpDriver.reply(responder, Self::create_terminal(&create, req).await)
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: TerminalOutputRequest,
                            responder: Responder<TerminalOutputResponse>,
                            _cx| {
                    AcpDriver.reply(responder, AcpDriver.terminal_output(&output, req).await)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: WaitForTerminalExitRequest,
                            responder: Responder<WaitForTerminalExitResponse>,
                            cx| {
                    let wait = Arc::clone(&wait);
                    cx.spawn(async move {
                        AcpDriver.reply(
                            responder,
                            AcpDriver.wait_for_terminal_exit(&wait, req).await,
                        )
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: KillTerminalRequest,
                            responder: Responder<KillTerminalResponse>,
                            _cx| {
                    AcpDriver.reply(responder, AcpDriver.kill_terminal(&kill, req).await)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: ReleaseTerminalRequest,
                            responder: Responder<ReleaseTerminalResponse>,
                            _cx| {
                    AcpDriver.reply(responder, AcpDriver.release_terminal(&release, req).await)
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
                Self::drive_session(cx, mcp_servers, resume, main, inputs).await
            })
            .await
    }

    fn reply<T: agent_client_protocol::JsonRpcResponse>(
        &self,
        responder: Responder<T>,
        result: Result<T, String>,
    ) -> Result<(), agent_client_protocol::Error> {
        match result {
            Ok(resp) => responder.respond(resp),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }

    async fn handle_read_file(
        req: ReadTextFileRequest,
        responder: Responder<ReadTextFileResponse>,
        shared: &Arc<AcpShared>,
    ) -> Result<(), agent_client_protocol::Error> {
        let scope = AcpFsScope { cwd: shared.cwd() };
        let result = tokio::task::spawn_blocking(move || scope.read(&req))
            .await
            .map_err(|error| format!("read task failed: {error}"))
            .and_then(|inner| inner);
        match result {
            Ok(content) => responder.respond(ReadTextFileResponse::new(content)),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }

    async fn handle_write_file(
        req: WriteTextFileRequest,
        responder: Responder<WriteTextFileResponse>,
        shared: &Arc<AcpShared>,
    ) -> Result<(), agent_client_protocol::Error> {
        let scope = AcpFsScope { cwd: shared.cwd() };
        let result = tokio::task::spawn_blocking(move || scope.write(&req))
            .await
            .map_err(|error| format!("write task failed: {error}"))
            .and_then(|inner| inner);
        match result {
            Ok(()) => responder.respond(WriteTextFileResponse::new()),
            Err(err) => responder.respond_with_internal_error(err),
        }
    }

    async fn handle_permission(
        req: RequestPermissionRequest,
        responder: Responder<RequestPermissionResponse>,
        perm_shared: &Arc<AcpShared>,
    ) -> Result<(), agent_client_protocol::Error> {
        let call_id = req.tool_call.tool_call_id.to_string();
        let Some((name, args_json)) = Self::resolve_approval_details(&req, perm_shared).await
        else {
            tracing::warn!(
                target: "acp",
                sid = %perm_shared.sid,
                call_id = %call_id,
                "ACP permission request omitted tool identity; cancelling"
            );
            return responder.respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Cancelled,
            ));
        };
        if Self::is_permissionless_tool(&name) || SafeVmuxCli::allows(&name, &args_json) {
            let outcome = match AcpPermissionOptions(&req.options).select(ApprovalDecision::Allow) {
                Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                None => RequestPermissionOutcome::Cancelled,
            };
            return responder.respond(RequestPermissionResponse::new(outcome));
        }
        let (tx, rx) = oneshot::channel();
        let token = perm_shared
            .next_perm_token
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        {
            let mut pending = perm_shared
                .pending_perms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if perm_shared
                .cancel_requested
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                return responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ));
            }
            pending.insert(call_id.clone(), (token, tx));
        }
        let _guard = PendingApprovalGuard {
            shared: Arc::clone(perm_shared),
            call_id: Some(call_id.clone()),
            token,
        };
        perm_shared.projection.approval_requested(RemoteApproval {
            call_id: call_id.clone(),
            name,
            args: vmux_api::json::JsonValue::parse_or_string(&args_json),
        });
        let decision = rx.await.unwrap_or(ApprovalDecision::Deny);
        drop(_guard);
        let outcome = match AcpPermissionOptions(&req.options).select(decision) {
            Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
            None => RequestPermissionOutcome::Cancelled,
        };
        responder.respond(RequestPermissionResponse::new(outcome))
    }

    async fn resolve_approval_details(
        request: &RequestPermissionRequest,
        shared: &AcpShared,
    ) -> Option<(String, String)> {
        let deadline = tokio::time::Instant::now() + AcpDriver::APPROVAL_DETAILS_WAIT;
        let mut updates = shared.projector_updates.subscribe();
        let query = ApprovalDetailsQuery::from_request(request);
        let fallback = query.fallback_if_identified();
        loop {
            let (response, receiver) = oneshot::channel();
            shared.projection.approval_details(query.clone(), response);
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

    async fn drain_stderr(stderr: tokio::process::ChildStderr, shared: Arc<AcpShared>) {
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
                    shared.stderr_tail.push(line);
                }
                Err(_) => break,
            }
        }
        shared.report_startup_exit();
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
