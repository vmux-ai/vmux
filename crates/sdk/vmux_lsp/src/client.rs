use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use vmux_profile::ProfilePaths;

use crate::framing::LspFrame;
use crate::platform::{LspEnvConfig, LspServerCommand, LspServerCommandSpec};
use crate::reader::Reader;
use crate::registry::ServerSpec;
use crate::semantic::SemanticLegend;
use crate::server_request::ServerInputSender;
use crate::store::{PackageStore, ServerPathEnv};
use crate::uri::{LspFilePath, LspFileUri};
use crate::{DiagnosticsSender, PendingReplies};

struct StderrDrain(std::process::ChildStderr);

impl StderrDrain {
    fn run(self, server: String) {
        const MAX_LINE_BYTES: u64 = 64 * 1024;
        let mut reader = BufReader::new(self.0);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match BufRead::read_until(
                &mut std::io::Read::take(&mut reader, MAX_LINE_BYTES),
                b'\n',
                &mut raw,
            ) {
                Ok(0) => break,
                Ok(_) => {
                    while matches!(raw.last(), Some(b'\n' | b'\r')) {
                        raw.pop();
                    }
                    let line = String::from_utf8_lossy(&raw);
                    tracing::debug!(server = %server, "lsp stderr: {line}");
                }
                Err(_) => break,
            }
        }
    }
}

struct ClientCapabilitiesSpec;

impl From<ClientCapabilitiesSpec> for lsp_types::ClientCapabilities {
    fn from(_: ClientCapabilitiesSpec) -> Self {
        lsp_types::ClientCapabilities {
            workspace: Some(lsp_types::WorkspaceClientCapabilities {
                apply_edit: Some(true),
                workspace_edit: Some(lsp_types::WorkspaceEditClientCapabilities {
                    document_changes: Some(true),
                    resource_operations: Some(vec![]),
                    failure_handling: Some(lsp_types::FailureHandlingKind::Abort),
                    ..Default::default()
                }),
                configuration: Some(true),
                workspace_folders: Some(true),
                ..Default::default()
            }),
            text_document: Some(lsp_types::TextDocumentClientCapabilities {
                hover: Some(lsp_types::HoverClientCapabilities {
                    content_format: Some(vec![lsp_types::MarkupKind::Markdown]),
                    ..Default::default()
                }),
                publish_diagnostics: Some(lsp_types::PublishDiagnosticsClientCapabilities {
                    related_information: Some(false),
                    ..Default::default()
                }),
                document_symbol: Some(lsp_types::DocumentSymbolClientCapabilities {
                    hierarchical_document_symbol_support: Some(true),
                    ..Default::default()
                }),
                semantic_tokens: Some(lsp_types::SemanticTokensClientCapabilities {
                    requests: lsp_types::SemanticTokensClientCapabilitiesRequests {
                        full: Some(lsp_types::SemanticTokensFullOptions::Bool(true)),
                        range: Some(false),
                    },
                    token_types: SemanticLegend::TOKEN_TYPES
                        .iter()
                        .map(|name| lsp_types::SemanticTokenType::new(name))
                        .collect(),
                    token_modifiers: Vec::new(),
                    formats: vec![lsp_types::TokenFormat::RELATIVE],
                    ..Default::default()
                }),
                ..Default::default()
            }),
            window: Some(lsp_types::WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

enum MonitorCommand {
    KillAndWait(crossbeam_channel::Sender<()>),
}

struct ServerProcessGuard {
    pending: PendingReplies,
    monitor_cmd: crossbeam_channel::Sender<MonitorCommand>,
}

impl Drop for ServerProcessGuard {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
}

pub struct ServerClient {
    identity: uuid::Uuid,
    process: ServerProcessGuard,
    outgoing: crossbeam_channel::Sender<serde_json::Value>,
    pending: PendingReplies,
    next_id: Arc<AtomicI64>,
    capabilities: Capabilities,
    exited: Arc<AtomicBool>,
    _reader: JoinHandle<()>,
    _writer: JoinHandle<()>,
    _stderr: JoinHandle<()>,
    _monitor: JoinHandle<()>,
}

impl ServerClient {
    pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
        LspFilePath::try_from(uri).ok().map(|path| path.0)
    }
}

#[derive(Default)]
pub struct Capabilities {
    server: lsp_types::ServerCapabilities,
    semantic: Option<SemanticLegend>,
}

impl From<&serde_json::Value> for Capabilities {
    fn from(reply: &serde_json::Value) -> Self {
        let server: lsp_types::ServerCapabilities = reply
            .get("result")
            .and_then(|result| result.get("capabilities"))
            .cloned()
            .and_then(|caps| serde_json::from_value(caps).ok())
            .unwrap_or_default();
        let semantic = SemanticLegend::from_capabilities(&server);
        Self { server, semantic }
    }
}

impl Capabilities {
    pub fn semantic_legend(&self) -> Option<&SemanticLegend> {
        self.semantic.as_ref()
    }

    pub fn allows(&self, method: &str) -> bool {
        crate::Capabilities::new(&self.server).provides(method)
    }
}

struct ServerCommand<'a>(&'a ServerSpec);

impl ServerCommand<'_> {
    fn launch(
        &self,
        root: &std::path::Path,
        diagnostics: DiagnosticsSender,
        inputs: ServerInputSender,
        wake: Option<std::task::Waker>,
        env: &LspEnvConfig,
    ) -> std::io::Result<ServerClient> {
        let path = ServerPathEnv::from(&PackageStore::from(ProfilePaths::current().lsp())).0;
        let mut command = LspServerCommand::from(LspServerCommandSpec {
            program: &self.0.command,
            args: &self.0.args,
            path_env: &path,
            env,
        })
        .0;
        vmux_process::LoginShellEnvironment::apply_isolation(&mut command);
        let mut child = command
            .current_dir(root)
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(std::io::Error::other(
                "language server stdio is unavailable",
            ));
        };
        let pending = PendingReplies::default();
        let (outgoing, out_rx) = crossbeam_channel::unbounded::<serde_json::Value>();
        let exited = Arc::new(AtomicBool::new(false));
        let identity = uuid::Uuid::new_v4();
        let diagnostics = diagnostics.with_transport(identity);
        let inputs = ServerInputSender {
            transport: Some(identity),
            ..inputs
        };
        let writer = std::thread::spawn(move || {
            while let Ok(msg) = out_rx.recv() {
                if LspFrame::new(msg).write(&mut stdin).is_err() {
                    break;
                }
            }
        });
        let dispatcher = Reader::new(pending.clone(), diagnostics, outgoing.clone(), inputs, root)
            .with_wake(wake.clone());
        let (reader_exited, reader_wake) = (exited.clone(), wake.clone());
        let reader = std::thread::spawn(move || {
            dispatcher.run(stdout);
            reader_exited.store(true, Ordering::Release);
            if let Some(wake) = reader_wake {
                wake.wake();
            }
        });
        let cmd_name = self.0.command.clone();
        let stderr_thread = std::thread::spawn(move || StderrDrain(stderr).run(cmd_name));
        let (monitor_cmd, cmd_rx) = crossbeam_channel::bounded::<MonitorCommand>(1);
        let monitor = ProcessMonitor {
            child,
            cmd_rx,
            exited: exited.clone(),
            pending: pending.clone(),
            wake,
        }
        .spawn();
        let mut client = ServerClient {
            identity,
            process: ServerProcessGuard {
                pending: pending.clone(),
                monitor_cmd,
            },
            outgoing,
            pending,
            next_id: Arc::new(AtomicI64::new(1)),
            capabilities: Capabilities::default(),
            exited,
            _reader: reader,
            _writer: writer,
            _stderr: stderr_thread,
            _monitor: monitor,
        };
        client.capabilities = RpcChannel(&client).initialize(root)?;
        Ok(client)
    }
}

struct ProcessMonitor {
    child: std::process::Child,
    cmd_rx: crossbeam_channel::Receiver<MonitorCommand>,
    exited: Arc<AtomicBool>,
    pending: PendingReplies,
    wake: Option<std::task::Waker>,
}

impl ProcessMonitor {
    fn spawn(mut self) -> JoinHandle<()> {
        std::thread::spawn(move || {
            loop {
                match self.cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(MonitorCommand::KillAndWait(ack)) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        self.exited.store(true, Ordering::Release);
                        self.pending
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .clear();
                        let _ = ack.send(());
                        break;
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        self.exited.store(true, Ordering::Release);
                        self.pending
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .clear();
                        break;
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if self.exited.load(Ordering::Acquire) {
                            let _ = self.child.kill();
                            let _ = self.child.wait();
                            break;
                        }
                        if self.child.try_wait().ok().flatten().is_some() {
                            self.exited.store(true, Ordering::Release);
                            self.pending
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .clear();
                            if let Some(wake) = &self.wake {
                                wake.wake_by_ref();
                            }
                            break;
                        }
                    }
                }
            }
        })
    }
}

struct RpcChannel<'a>(&'a ServerClient);

impl RpcChannel<'_> {
    fn notify(&self, method: &str, params: serde_json::Value) {
        let _ = self.0.outgoing.send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    fn send_request(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> (i64, crossbeam_channel::Receiver<serde_json::Value>) {
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = crossbeam_channel::unbounded();
        self.0
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id, tx);
        if self
            .0
            .outgoing
            .send(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))
            .is_err()
        {
            self.0
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&id);
        }
        (id, rx)
    }

    fn cancel_request(&self, id: i64) {
        let removed = self
            .0
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&id)
            .is_some();
        if removed {
            self.notify("$/cancelRequest", serde_json::json!({ "id": id }));
        }
    }

    fn request(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> std::io::Result<serde_json::Value> {
        let (id, rx) = self.send_request(method, params);
        rx.recv_timeout(timeout).map_err(|_| {
            self.0
                .pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            std::io::Error::new(std::io::ErrorKind::TimedOut, "lsp request timed out")
        })
    }

    fn initialize(&self, root: &std::path::Path) -> std::io::Result<Capabilities> {
        let root_uri = LspFileUri::try_from(root)
            .map(|uri| uri.0)
            .unwrap_or_default();
        let params = serde_json::json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "capabilities": lsp_types::ClientCapabilities::from(ClientCapabilitiesSpec),
            "clientInfo": { "name": "vmux" }
        });
        let reply = self.request("initialize", params, Duration::from_secs(10))?;
        if let Some(error) = reply.get("error").filter(|v| !v.is_null()) {
            return Err(std::io::Error::other(format!(
                "lsp initialize failed: {error}"
            )));
        }
        self.notify("initialized", serde_json::json!({}));
        Ok(Capabilities::from(&reply))
    }
}

impl ServerClient {
    pub fn spawn(
        spec: &ServerSpec,
        root: &std::path::Path,
        diagnostics: DiagnosticsSender,
        inputs: ServerInputSender,
    ) -> std::io::Result<Self> {
        let env = LspEnvConfig::default();
        ServerCommand(spec).launch(root, diagnostics, inputs, None, &env)
    }

    pub fn spawn_with_wake(
        spec: &ServerSpec,
        root: &std::path::Path,
        diagnostics: DiagnosticsSender,
        inputs: ServerInputSender,
        wake: Option<std::task::Waker>,
        env: &LspEnvConfig,
    ) -> std::io::Result<Self> {
        ServerCommand(spec).launch(root, diagnostics, inputs, wake, env)
    }

    pub fn provides(&self, method: &str) -> bool {
        self.capabilities.allows(method)
    }

    pub fn semantic_legend(&self) -> Option<&SemanticLegend> {
        self.capabilities.semantic_legend()
    }

    pub fn send_request(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> (i64, crossbeam_channel::Receiver<serde_json::Value>) {
        RpcChannel(self).send_request(method, params)
    }

    pub fn cancel_request(&self, id: i64) {
        RpcChannel(self).cancel_request(id);
    }

    pub fn did_open(&self, uri: &str, language_id: &str, version: i32, text: &str) {
        RpcChannel(self).notify(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language_id,
                    "version": version,
                    "text": text,
                }
            }),
        );
    }

    pub fn did_change(&self, uri: &str, version: i32, text: &str) {
        RpcChannel(self).notify(
            "textDocument/didChange",
            serde_json::json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": text }]
            }),
        );
    }

    pub fn did_close(&self, uri: &str) {
        RpcChannel(self).notify(
            "textDocument/didClose",
            serde_json::json!({ "textDocument": { "uri": uri } }),
        );
    }

    pub fn shutdown(&mut self) {
        let rpc = RpcChannel(self);
        let _ = rpc.request("shutdown", serde_json::Value::Null, Duration::from_secs(2));
        rpc.notify("exit", serde_json::json!({}));
        let (ack_tx, ack_rx) = crossbeam_channel::bounded(1);
        if self
            .process
            .monitor_cmd
            .send(MonitorCommand::KillAndWait(ack_tx))
            .is_ok()
        {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
        self.exited.store(true, Ordering::Release);
    }
}

impl From<ServerClient> for crate::Transport {
    fn from(client: ServerClient) -> Self {
        let identity = client.identity;
        let outgoing = client.outgoing.clone();
        let pending = client.pending.clone();
        let next_id = client.next_id.clone();
        let capabilities = client.capabilities.server.clone();
        let exited = client.exited.clone();
        let handle = crate::TransportHandle::new(
            outgoing,
            pending,
            next_id,
            capabilities,
            exited,
            Some(Arc::new(client)),
        );
        Self::with_identity(handle, identity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    impl Capabilities {
        fn advertising(capabilities: serde_json::Value) -> Self {
            Self::from(&json!({ "id": 1, "result": { "capabilities": capabilities } }))
        }
    }

    #[test]
    fn a_server_that_said_nothing_is_asked_for_nothing() {
        let caps = Capabilities::advertising(json!({}));
        assert!(!caps.allows("textDocument/hover"));
        assert!(!caps.allows("textDocument/foldingRange"));
        assert!(!caps.allows("textDocument/documentSymbol"));
    }

    #[test]
    fn an_explicit_false_is_honoured() {
        assert!(
            !Capabilities::advertising(json!({ "definitionProvider": false }))
                .allows("textDocument/definition")
        );
        assert!(
            Capabilities::advertising(json!({ "definitionProvider": true }))
                .allows("textDocument/definition")
        );
    }

    #[test]
    fn options_objects_count_as_provided() {
        let caps = Capabilities::advertising(json!({
            "renameProvider": { "prepareProvider": true },
            "codeActionProvider": { "codeActionKinds": ["quickfix"] },
            "hoverProvider": { "workDoneProgress": false },
        }));
        assert!(caps.allows("textDocument/rename"));
        assert!(caps.allows("textDocument/codeAction"));
        assert!(caps.allows("textDocument/hover"));
    }

    #[test]
    fn a_method_we_do_not_model_is_not_blocked() {
        assert!(Capabilities::advertising(json!({})).allows("textDocument/didOpen"));
    }

    #[test]
    fn an_unparseable_reply_provides_nothing() {
        let caps = Capabilities::from(&json!({ "id": 1, "result": "not an object" }));
        assert!(!caps.allows("textDocument/hover"));
    }
}
