use std::path::PathBuf;

use crate::lsp::{LspDiagnosticsSender, PendingMap};

use crate::lsp::framing::LspFrame;
use crate::lsp::reader::Reader;
use crate::lsp::registry::ServerSpec;
use crate::lsp::server_request::ServerInputSender;
use crate::lsp::store::PackageStore;
use crate::lsp::uri::{LspFilePath, LspFileUri};
use crate::platform::{EditorPlatform, Host};
use std::collections::HashMap;
use std::io::BufReader;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use vmux_ecs::profile::ProfilePaths;

use std::io::BufRead;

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
                    token_types: crate::lsp::semantic::SemanticLegend::TOKEN_TYPES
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

struct ServerProcessGuard {
    child: Arc<Mutex<Option<Child>>>,
    pending: PendingMap,
    _monitor_stop: crossbeam_channel::Sender<()>,
}

impl Drop for ServerProcessGuard {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        if let Some(mut child) = self
            .child
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = child.kill();
            bevy_tasks::IoTaskPool::get()
                .spawn(async move {
                    let _ = child.wait();
                })
                .detach();
        }
    }
}

pub struct ServerClient {
    identity: uuid::Uuid,
    process: ServerProcessGuard,
    outgoing: crossbeam_channel::Sender<serde_json::Value>,
    pending: PendingMap,
    next_id: Arc<AtomicI64>,
    capabilities: Capabilities,
    exited: Arc<AtomicBool>,
    _reader: JoinHandle<()>,
    _writer: JoinHandle<()>,
    _stderr: JoinHandle<()>,
    _monitor: JoinHandle<()>,
}

impl ServerClient {
    pub(crate) fn path_from_uri(uri: &str) -> Option<PathBuf> {
        LspFilePath::try_from(uri).ok().map(|path| path.0)
    }
}

#[derive(Default)]
pub struct Capabilities {
    server: lsp_types::ServerCapabilities,
    semantic: Option<crate::lsp::semantic::SemanticLegend>,
}

impl From<&serde_json::Value> for Capabilities {
    fn from(reply: &serde_json::Value) -> Self {
        let server: lsp_types::ServerCapabilities = reply
            .get("result")
            .and_then(|result| result.get("capabilities"))
            .cloned()
            .and_then(|caps| serde_json::from_value(caps).ok())
            .unwrap_or_default();
        let semantic = crate::lsp::semantic::SemanticLegend::from_capabilities(&server);
        Self { server, semantic }
    }
}

impl Capabilities {
    pub fn semantic_legend(&self) -> Option<&crate::lsp::semantic::SemanticLegend> {
        self.semantic.as_ref()
    }

    pub fn allows(&self, method: &str) -> bool {
        vmux_lsp::Capabilities::new(&self.server).provides(method)
    }
}

struct ServerCommand<'a>(&'a ServerSpec);

impl ServerCommand<'_> {
    fn launch(
        &self,
        root: &std::path::Path,
        diagnostics: LspDiagnosticsSender,
        inputs: ServerInputSender,
        wake: Option<std::task::Waker>,
        env: &crate::platform::EditorEnvConfig,
    ) -> std::io::Result<ServerClient> {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let path = PackageStore::at(ProfilePaths::current().lsp()).server_path_env();
        let mut command = Host::prepare_lsp_command(&self.0.command, &self.0.args, &path, env);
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
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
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
        let child = Arc::new(Mutex::new(Some(child)));
        let (monitor_stop, stop_rx) = crossbeam_channel::bounded::<()>(0);
        let (mon_child, mon_exited, mon_pending) = (child.clone(), exited.clone(), pending.clone());
        let monitor = std::thread::spawn(move || {
            while stop_rx.recv_timeout(Duration::from_millis(250))
                == Err(crossbeam_channel::RecvTimeoutError::Timeout)
                && !mon_exited.load(Ordering::Acquire)
            {
                let done = mon_child
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                    .is_none_or(|c| c.try_wait().ok().flatten().is_some());
                if done {
                    mon_exited.store(true, Ordering::Release);
                    mon_pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clear();
                    if let Some(wake) = &wake {
                        wake.wake_by_ref();
                    }
                    break;
                }
            }
        });
        let mut client = ServerClient {
            identity,
            process: ServerProcessGuard {
                child,
                pending: pending.clone(),
                _monitor_stop: monitor_stop,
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
        diagnostics: LspDiagnosticsSender,
        inputs: ServerInputSender,
    ) -> std::io::Result<Self> {
        let env = Host::read_env_config();
        ServerCommand(spec).launch(root, diagnostics, inputs, None, &env)
    }

    pub fn spawn_with_wake(
        spec: &ServerSpec,
        root: &std::path::Path,
        diagnostics: LspDiagnosticsSender,
        inputs: ServerInputSender,
        wake: Option<std::task::Waker>,
        env: &crate::platform::EditorEnvConfig,
    ) -> std::io::Result<Self> {
        ServerCommand(spec).launch(root, diagnostics, inputs, wake, env)
    }

    pub fn provides(&self, method: &str) -> bool {
        self.capabilities.allows(method)
    }

    pub fn semantic_legend(&self) -> Option<&crate::lsp::semantic::SemanticLegend> {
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
        if let Some(child) = self
            .process
            .child
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_mut()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.exited.store(true, Ordering::Release);
    }
}

impl From<ServerClient> for vmux_lsp::Transport {
    fn from(client: ServerClient) -> Self {
        let identity = client.identity;
        let outgoing = client.outgoing.clone();
        let pending = client.pending.clone();
        let next_id = client.next_id.clone();
        let capabilities = client.capabilities.server.clone();
        let exited = client.exited.clone();
        let handle = vmux_lsp::TransportHandle::new(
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
