use std::io::BufReader;
use std::path::PathBuf;
use std::process::ChildStdout;
use std::task::Waker;

use serde_json::Value;

use crate::client::ServerClient;
use crate::framing::LspFrame;
use crate::server_request::{ApplyEditInput, ReplyHandle, ServerInputSender, ServerLogInput};
use crate::uri::LspFileUri;
use crate::wire::{ErrorCode, Incoming, RequestId};
use crate::{DiagnosticsSender, PendingReplies, ReceivedDiagnostics};

pub struct Reader {
    pending: PendingReplies,
    diagnostics: DiagnosticsSender,
    outgoing: crossbeam_channel::Sender<Value>,
    inputs: ServerInputSender,
    root_uri: String,
    root_name: String,
    root: PathBuf,
    wake: Option<Waker>,
}

impl Reader {
    pub fn new(
        pending: PendingReplies,
        diagnostics: DiagnosticsSender,
        outgoing: crossbeam_channel::Sender<Value>,
        inputs: ServerInputSender,
        root: &std::path::Path,
    ) -> Self {
        let root_uri = LspFileUri::try_from(root).map_or_else(|_| String::new(), |u| u.0);
        let root_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        Self {
            pending,
            diagnostics,
            outgoing,
            inputs,
            root_uri,
            root_name,
            root: root.to_path_buf(),
            wake: None,
        }
    }

    pub(crate) fn with_wake(mut self, wake: Option<Waker>) -> Self {
        self.wake = wake;
        self
    }

    pub fn run(self, stdout: ChildStdout) {
        let mut r = BufReader::new(stdout);
        while let Ok(Some(frame)) = LspFrame::read(&mut r) {
            self.dispatch(Value::from(frame));
        }
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        if let Some(wake) = &self.wake {
            wake.wake_by_ref();
        }
    }

    fn dispatch(&self, msg: Value) {
        let responder = ServerResponder(self);
        match Incoming::parse(msg) {
            Incoming::Response { id, body } => responder.resolve(id, body),
            Incoming::Request { id, method, params } => responder.answer(id, &method, params),
            Incoming::Notification { method, params } => match method.as_str() {
                "textDocument/publishDiagnostics" => responder.publish_diagnostics(params),
                "window/showMessage" | "window/logMessage" => responder.log(params),
                _ => {}
            },
            Incoming::Invalid => {}
        }
        if let Some(wake) = &self.wake {
            wake.wake_by_ref();
        }
    }
}

struct ServerResponder<'a>(&'a Reader);

impl ServerResponder<'_> {
    fn resolve(&self, id: RequestId, body: Value) {
        if let Ok(key) = i64::try_from(&id)
            && let Some(tx) = self
                .0
                .pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&key)
        {
            let _ = tx.send(body);
        }
    }

    fn answer(&self, id: RequestId, method: &str, params: Value) {
        match method {
            "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create"
            | "workspace/semanticTokens/refresh"
            | "workspace/codeLens/refresh"
            | "workspace/inlayHint/refresh"
            | "workspace/diagnostic/refresh" => {
                let _ = self.0.outgoing.send(id.ok(Value::Null));
            }
            "workspace/workspaceFolders" => {
                let folders =
                    serde_json::json!([{ "uri": self.0.root_uri, "name": self.0.root_name }]);
                let _ = self.0.outgoing.send(id.ok(folders));
            }
            "workspace/configuration" => {
                let sections = params
                    .get("items")
                    .and_then(|v| v.as_array())
                    .map_or(0, |items| items.len());
                let _ = self
                    .0
                    .outgoing
                    .send(id.ok(Value::Array(vec![Value::Null; sections])));
            }
            "workspace/applyEdit" => self.forward_apply_edit(id, params),
            _ => {
                let _ = self.0.outgoing.send(id.err(ErrorCode::MethodNotFound));
            }
        }
    }

    fn forward_apply_edit(&self, id: RequestId, params: Value) {
        let Ok(params) = serde_json::from_value::<lsp_types::ApplyWorkspaceEditParams>(params)
        else {
            let _ = self.0.outgoing.send(id.err(ErrorCode::InvalidParams));
            return;
        };
        let reply = ReplyHandle::new(id, self.0.outgoing.clone());
        let input = ApplyEditInput {
            reply: reply.clone(),
            root: self.0.root.clone(),
            params,
            server: self.0.inputs.server,
            transport: self.0.inputs.transport,
        };
        if self.0.inputs.apply_edits.send(input).is_err() {
            reply.err(ErrorCode::RequestCancelled);
        }
    }

    fn publish_diagnostics(&self, params: Value) {
        let Ok(parsed) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(params)
        else {
            return;
        };
        let Some(path) = ServerClient::path_from_uri(parsed.uri.as_str()) else {
            return;
        };
        self.0.diagnostics.send(ReceivedDiagnostics {
            path,
            diagnostics: parsed.diagnostics,
            version: parsed.version,
            server: None,
            transport: None,
        });
    }

    fn log(&self, params: Value) {
        let Ok(parsed) = serde_json::from_value::<lsp_types::LogMessageParams>(params) else {
            return;
        };
        let _ = self.0.inputs.logs.send(ServerLogInput {
            level: parsed.typ,
            text: parsed.message,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    struct Harness {
        reader: Reader,
        diagnostics: crate::DiagnosticsInbox,
        sent: crossbeam_channel::Receiver<Value>,
        apply_edits: vmux_ecs::channel::AsyncChannel<ApplyEditInput>,
        logs: vmux_ecs::channel::AsyncChannel<ServerLogInput>,
    }

    impl Harness {
        fn start() -> Self {
            let (outgoing, sent) = crossbeam_channel::unbounded();
            let (apply_edit_tx, apply_edits) =
                vmux_ecs::channel::ChannelSender::<ApplyEditInput>::unbounded();
            let (log_tx, logs) = vmux_ecs::channel::ChannelSender::<ServerLogInput>::unbounded();
            let (diagnostics, inbox) = DiagnosticsSender::channel();
            let reader = Reader::new(
                PendingReplies::default(),
                diagnostics,
                outgoing,
                ServerInputSender {
                    transport: None,
                    apply_edits: apply_edit_tx,
                    logs: log_tx,
                    server: None,
                },
                std::path::Path::new("/tmp/proj"),
            );
            Self {
                reader,
                diagnostics: inbox,
                sent,
                apply_edits,
                logs,
            }
        }

        fn reply_to(&self, msg: Value) -> Value {
            self.reader.dispatch(msg);
            self.sent.try_recv().expect("a request must be answered")
        }

        fn with_response_wake(
            mut self,
            response: crossbeam_channel::Receiver<Value>,
            delivered: mpsc::Sender<Value>,
        ) -> Self {
            self.reader =
                self.reader
                    .with_wake(Some(Waker::from(std::sync::Arc::new(ResponseWake {
                        response,
                        delivered,
                    }))));
            self
        }
    }

    struct ResponseWake {
        response: crossbeam_channel::Receiver<Value>,
        delivered: mpsc::Sender<Value>,
    }

    impl std::task::Wake for ResponseWake {
        fn wake(self: std::sync::Arc<Self>) {
            self.delivered
                .send(
                    self.response
                        .try_recv()
                        .expect("response published before wake"),
                )
                .unwrap();
        }
    }

    #[test]
    fn response_is_published_before_the_runner_is_woken() {
        let harness = Harness::start();
        let (sender, response) = crossbeam_channel::bounded(1);
        harness.reader.pending.lock().unwrap().insert(5, sender);
        let (delivered, received) = mpsc::channel();
        let harness = harness.with_response_wake(response, delivered);
        harness
            .reader
            .dispatch(json!({ "jsonrpc": "2.0", "id": 5, "result": "ready" }));
        assert_eq!(received.try_recv().unwrap()["result"], "ready");
        assert!(harness.reader.pending.lock().unwrap().is_empty());
    }

    #[test]
    fn publish_diagnostics_lands_in_outbox() {
        let h = Harness::start();
        h.reader.dispatch(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": "file:///tmp/main.rs",
                "diagnostics": [{
                    "range": {"start": {"line": 1, "character": 2},
                              "end": {"line": 1, "character": 5}},
                    "severity": 1,
                    "message": "boom",
                    "source": "rustc"
                }]
            }
        }));
        let q: Vec<_> = h.diagnostics.0.try_iter().collect();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].path, PathBuf::from("/tmp/main.rs"));
        assert_eq!(q[0].diagnostics[0].message, "boom");
        assert_eq!(q[0].version, None);
        h.reader.dispatch(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": "file:///tmp/main.rs", "version": 7, "diagnostics": [] }
        }));
        let versioned: Vec<_> = h.diagnostics.0.try_iter().collect();
        assert_eq!(versioned.len(), 1);
        assert_eq!(versioned[0].path, PathBuf::from("/tmp/main.rs"));
        assert_eq!(versioned[0].version, Some(7));
        assert!(versioned[0].diagnostics.is_empty());
    }

    #[test]
    fn response_routes_to_pending_sender() {
        let h = Harness::start();
        let (tx, rx) = crossbeam_channel::unbounded();
        h.reader.pending.lock().unwrap().insert(7, tx);
        h.reader
            .dispatch(json!({"jsonrpc": "2.0", "id": 7, "result": {}}));
        let got = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(got["id"], 7);
        assert!(
            h.reader.pending.lock().unwrap().is_empty(),
            "pending entry consumed"
        );
    }

    #[test]
    fn unknown_notification_is_ignored() {
        let h = Harness::start();
        h.reader
            .dispatch(json!({"method": "telemetry/event", "params": {}}));
        assert!(h.diagnostics.0.try_iter().next().is_none());
        assert!(
            h.sent.try_recv().is_err(),
            "a notification is never answered"
        );
    }

    #[test]
    fn unknown_request_gets_method_not_found() {
        let h = Harness::start();
        let reply = h.reply_to(json!({"id": 4, "method": "window/showDocument", "params": {}}));
        assert_eq!(reply["id"], 4);
        assert_eq!(reply["error"]["code"], -32601);
    }

    #[test]
    fn register_capability_is_acknowledged() {
        let h = Harness::start();
        let reply = h.reply_to(json!({
            "id": 1, "method": "client/registerCapability", "params": {"registrations": []},
        }));
        assert!(reply["result"].is_null());
        assert!(reply.get("error").is_none(), "must not be an error");
    }

    #[test]
    fn workspace_folders_names_the_root() {
        let h = Harness::start();
        let reply = h.reply_to(json!({"id": 2, "method": "workspace/workspaceFolders"}));
        assert_eq!(reply["result"][0]["name"], "proj");
        assert_eq!(reply["result"][0]["uri"], "file:///tmp/proj");
    }

    #[test]
    fn configuration_answers_one_entry_per_requested_section() {
        let h = Harness::start();
        let reply = h.reply_to(json!({
            "id": 3,
            "method": "workspace/configuration",
            "params": {"items": [{"section": "rust-analyzer"}, {"section": "files"}]},
        }));
        assert_eq!(reply["result"], json!([null, null]));
    }

    #[test]
    fn apply_edit_reaches_the_world_unanswered() {
        let h = Harness::start();
        h.reader.dispatch(json!({
            "id": 9,
            "method": "workspace/applyEdit",
            "params": {"edit": {"changes": {}}},
        }));
        assert!(
            h.sent.try_recv().is_err(),
            "the world answers applyEdit, not the reader"
        );
        assert!(h.apply_edits.try_recv().is_some());
    }

    #[test]
    fn malformed_apply_edit_is_refused_rather_than_forwarded() {
        let h = Harness::start();
        let reply = h.reply_to(json!({"id": 9, "method": "workspace/applyEdit", "params": 7}));
        assert_eq!(reply["error"]["code"], -32602);
        assert!(
            h.apply_edits.try_recv().is_none(),
            "nothing reaches the world"
        );
    }

    #[test]
    fn log_messages_reach_the_world() {
        let h = Harness::start();
        h.reader.dispatch(json!({
            "method": "window/logMessage",
            "params": {"type": 1, "message": "boom"},
        }));
        assert_eq!(
            h.logs
                .try_recv()
                .expect("a log notification should be observable")
                .text,
            "boom"
        );
    }
}
