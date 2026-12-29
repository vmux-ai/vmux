use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use vmux_profile::Paths;

use crate::framing::Frame;
use crate::platform::{EnvConfig, LspServerCommand, LspServerCommandSpec};
use crate::reader::{Reader, ServerResponder};
use crate::registry::ServerSpec;
use crate::semantic::SemanticLegend;
use crate::server_request::ServerInputSender;
use crate::store::{PackageStore, ServerPathEnv};
use crate::uri::{FilePath, FileUri};
use crate::{DiagnosticsSender, PendingReplies};

struct StderrDrain {
    stderr: std::process::ChildStderr,
    server: String,
}

impl From<StderrDrain> for () {
    fn from(drain: StderrDrain) -> Self {
        const MAX_LINE_BYTES: u64 = 64 * 1024;
        let mut reader = BufReader::new(drain.stderr);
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
                    tracing::debug!(server = %drain.server, "lsp stderr: {line}");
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

struct ServerProcessGuard {
    pending: PendingReplies,
    _monitor_cmd: crossbeam_channel::Sender<()>,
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
    _process: ServerProcessGuard,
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

#[derive(Default)]
pub struct Capabilities {
    server: lsp_types::ServerCapabilities,
}

impl From<&serde_json::Value> for Capabilities {
    fn from(reply: &serde_json::Value) -> Self {
        let server: lsp_types::ServerCapabilities = reply
            .get("result")
            .and_then(|result| result.get("capabilities"))
            .cloned()
            .and_then(|caps| serde_json::from_value(caps).ok())
            .unwrap_or_default();
        Self { server }
    }
}

impl TryFrom<(&ServerClient, &Path)> for Capabilities {
    type Error = std::io::Error;

    fn try_from((client, root): (&ServerClient, &Path)) -> std::io::Result<Self> {
        let root_uri = FileUri::try_from(root).map(|uri| uri.0).unwrap_or_default();
        let params = serde_json::json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "capabilities": lsp_types::ClientCapabilities::from(ClientCapabilitiesSpec),
            "clientInfo": { "name": "vmux" }
        });
        let id = client.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = crossbeam_channel::unbounded();
        client
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id, tx);
        if client
            .outgoing
            .send(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "initialize",
                "params": params,
            }))
            .is_err()
        {
            client
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&id);
        }
        let reply = rx.recv_timeout(Duration::from_secs(10)).map_err(|_| {
            client
                .pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            std::io::Error::new(std::io::ErrorKind::TimedOut, "lsp request timed out")
        })?;
        if let Some(error) = reply.get("error").filter(|v| !v.is_null()) {
            return Err(std::io::Error::other(format!(
                "lsp initialize failed: {error}"
            )));
        }
        let _ = client.outgoing.send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "initialized",
            "params": {},
        }));
        Ok(Self::from(&reply))
    }
}

struct ProcessMonitor {
    child: std::process::Child,
    cmd_rx: crossbeam_channel::Receiver<()>,
    exited: Arc<AtomicBool>,
    pending: PendingReplies,
    wake: Option<std::task::Waker>,
}

impl From<ProcessMonitor> for JoinHandle<()> {
    fn from(mut monitor: ProcessMonitor) -> Self {
        std::thread::spawn(move || {
            loop {
                match monitor.cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(()) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        let _ = monitor.child.kill();
                        let _ = monitor.child.wait();
                        monitor.exited.store(true, Ordering::Release);
                        monitor
                            .pending
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .clear();
                        break;
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if monitor.exited.load(Ordering::Acquire) {
                            let _ = monitor.child.kill();
                            let _ = monitor.child.wait();
                            break;
                        }
                        if monitor.child.try_wait().ok().flatten().is_some() {
                            monitor.exited.store(true, Ordering::Release);
                            monitor
                                .pending
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .clear();
                            if let Some(wake) = &monitor.wake {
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

impl
    TryFrom<(
        &ServerSpec,
        &Path,
        DiagnosticsSender,
        ServerInputSender,
        Option<std::task::Waker>,
        &EnvConfig,
    )> for ServerClient
{
    type Error = std::io::Error;

    fn try_from(
        (spec, root, diagnostics, inputs, wake, env): (
            &ServerSpec,
            &Path,
            DiagnosticsSender,
            ServerInputSender,
            Option<std::task::Waker>,
            &EnvConfig,
        ),
    ) -> std::io::Result<Self> {
        let path = ServerPathEnv::from(&PackageStore::from(Paths::current().lsp())).0;
        let mut command = LspServerCommand::from(LspServerCommandSpec {
            program: &spec.command,
            args: &spec.args,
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
                if Frame::new(msg).write(&mut stdin).is_err() {
                    break;
                }
            }
        });
        let dispatcher = Reader::from((
            pending.clone(),
            diagnostics,
            outgoing.clone(),
            inputs,
            root,
            wake.clone(),
        ));
        let (reader_exited, reader_wake) = (exited.clone(), wake.clone());
        let reader = std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Ok(Some(frame)) = Frame::read(&mut r) {
                let () = ServerResponder {
                    reader: &dispatcher,
                    message: serde_json::Value::from(frame),
                }
                .into();
            }
            dispatcher
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clear();
            reader_exited.store(true, Ordering::Release);
            if let Some(wake) = reader_wake {
                wake.wake();
            }
        });
        let server = spec.command.clone();
        let stderr_thread = std::thread::spawn(move || {
            let () = StderrDrain { stderr, server }.into();
        });
        let (monitor_cmd, cmd_rx) = crossbeam_channel::bounded::<()>(1);
        let monitor = JoinHandle::from(ProcessMonitor {
            child,
            cmd_rx,
            exited: exited.clone(),
            pending: pending.clone(),
            wake,
        });
        let mut client = Self {
            identity,
            _process: ServerProcessGuard {
                pending: pending.clone(),
                _monitor_cmd: monitor_cmd,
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
        client.capabilities = Capabilities::try_from((&client, root))?;
        Ok(client)
    }
}

impl ServerClient {
    pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
        FilePath::try_from(uri).ok().map(|path| path.0)
    }

    pub fn spawn(
        spec: &ServerSpec,
        root: &Path,
        diagnostics: DiagnosticsSender,
        inputs: ServerInputSender,
    ) -> std::io::Result<Self> {
        Self::try_from((spec, root, diagnostics, inputs, None, &EnvConfig::default()))
    }

    pub fn spawn_with_wake(
        spec: &ServerSpec,
        root: &Path,
        diagnostics: DiagnosticsSender,
        inputs: ServerInputSender,
        wake: Option<std::task::Waker>,
        env: &EnvConfig,
    ) -> std::io::Result<Self> {
        Self::try_from((spec, root, diagnostics, inputs, wake, env))
    }

    pub fn did_open(&self, uri: &str, language_id: &str, version: i32, text: &str) {
        let _ = self.outgoing.send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": uri,
                    "languageId": language_id,
                    "version": version,
                    "text": text,
                }
            },
        }));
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

        fn allows(&self, method: &str) -> bool {
            crate::Capabilities::new(&self.server).provides(method)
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
