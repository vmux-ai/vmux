use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;

use serde_json::Value;

use crate::server_request::{
    ApplyEditInput, ErrorReplySent, ReplyHandle, ServerInputSender, ServerLogInput,
};
use crate::uri::{FilePath, FileUri};
use crate::wire::{ErrorCode, Incoming, JsonRpcReply, RequestId};
use crate::{DiagnosticsSender, DiagnosticsSent, PendingReplyInbox, ReceivedDiagnostics};

pub struct Reader {
    pub(crate) pending: PendingReplyInbox,
    pub(crate) entries: HashMap<i64, (mpsc::SyncSender<Value>, Arc<AtomicBool>)>,
    diagnostics: DiagnosticsSender,
    outgoing: mpsc::SyncSender<Value>,
    inputs: ServerInputSender,
    root_uri: String,
    root_name: String,
    root: PathBuf,
    wake: Option<Waker>,
}

impl
    From<(
        PendingReplyInbox,
        DiagnosticsSender,
        mpsc::SyncSender<Value>,
        ServerInputSender,
        &Path,
        Option<Waker>,
    )> for Reader
{
    fn from(
        (pending, diagnostics, outgoing, inputs, root, wake): (
            PendingReplyInbox,
            DiagnosticsSender,
            mpsc::SyncSender<Value>,
            ServerInputSender,
            &Path,
            Option<Waker>,
        ),
    ) -> Self {
        let root_uri = FileUri::try_from(root).map_or_else(|_| String::new(), |u| u.0);
        let root_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        Self {
            pending,
            entries: HashMap::new(),
            diagnostics,
            outgoing,
            inputs,
            root_uri,
            root_name,
            root: root.to_path_buf(),
            wake,
        }
    }
}

pub(crate) struct ServerResponder<'a> {
    pub(crate) reader: &'a mut Reader,
    pub(crate) message: Value,
}

struct ServerRequestReply<'a> {
    reader: &'a Reader,
    id: RequestId,
    method: String,
    params: Value,
}

impl From<ServerRequestReply<'_>> for () {
    fn from(request: ServerRequestReply<'_>) -> Self {
        let ServerRequestReply {
            reader,
            id,
            method,
            params,
        } = request;
        match method.as_str() {
            "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create"
            | "workspace/semanticTokens/refresh"
            | "workspace/codeLens/refresh"
            | "workspace/inlayHint/refresh"
            | "workspace/diagnostic/refresh" => {
                let _ = reader
                    .outgoing
                    .try_send(JsonRpcReply::from((&id, Value::Null)).0);
            }
            "workspace/workspaceFolders" => {
                let folders =
                    serde_json::json!([{ "uri": reader.root_uri, "name": reader.root_name }]);
                let _ = reader
                    .outgoing
                    .try_send(JsonRpcReply::from((&id, folders)).0);
            }
            "workspace/configuration" => {
                let sections = params
                    .get("items")
                    .and_then(|v| v.as_array())
                    .map_or(0, |items| items.len());
                let _ = reader.outgoing.try_send(
                    JsonRpcReply::from((&id, Value::Array(vec![Value::Null; sections]))).0,
                );
            }
            "workspace/applyEdit" => {
                if let Ok(params) =
                    serde_json::from_value::<lsp_types::ApplyWorkspaceEditParams>(params)
                {
                    let reply = ReplyHandle {
                        id,
                        outgoing: reader.outgoing.clone(),
                    };
                    let input = ApplyEditInput {
                        reply: reply.clone(),
                        root: reader.root.clone(),
                        params,
                        server: reader.inputs.server,
                        transport: reader.inputs.transport,
                    };
                    if reader.inputs.apply_edits.send(input).is_err() {
                        let _ = ErrorReplySent::from((&reply, ErrorCode::RequestCancelled));
                    }
                } else {
                    let _ = reader
                        .outgoing
                        .try_send(JsonRpcReply::from((&id, ErrorCode::InvalidParams)).0);
                }
            }
            _ => {
                let _ = reader
                    .outgoing
                    .try_send(JsonRpcReply::from((&id, ErrorCode::MethodNotFound)).0);
            }
        }
    }
}

impl From<ServerResponder<'_>> for () {
    fn from(responder: ServerResponder<'_>) -> Self {
        let reader = responder.reader;
        match Incoming::from(responder.message) {
            Incoming::Response { id, body } => {
                for entry in reader.pending.register.drain() {
                    reader
                        .entries
                        .insert(entry.id, (entry.sender, entry.active));
                }
                for canceled in reader.pending.cancel.drain() {
                    reader.entries.remove(&canceled);
                }
                if let Ok(key) = i64::try_from(&id)
                    && let Some((tx, active)) = reader.entries.remove(&key)
                    && active.swap(false, Ordering::AcqRel)
                {
                    let _ = tx.send(body);
                }
            }
            Incoming::Request { id, method, params } => {
                let () = ServerRequestReply {
                    reader: &*reader,
                    id,
                    method,
                    params,
                }
                .into();
            }
            Incoming::Notification { method, params } => match method.as_str() {
                "textDocument/publishDiagnostics" => {
                    if let Ok(parsed) =
                        serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(params)
                        && let Ok(FilePath(path)) = FilePath::try_from(parsed.uri.as_str())
                    {
                        let _ = DiagnosticsSent::from((
                            &reader.diagnostics,
                            ReceivedDiagnostics {
                                path,
                                diagnostics: parsed.diagnostics,
                                version: parsed.version,
                                server: None,
                                transport: None,
                            },
                        ));
                    }
                }
                "window/showMessage" | "window/logMessage" => {
                    if let Ok(parsed) =
                        serde_json::from_value::<lsp_types::LogMessageParams>(params)
                    {
                        let _ = reader.inputs.logs.send(ServerLogInput {
                            level: parsed.typ,
                            text: parsed.message,
                        });
                    }
                }
                _ => {}
            },
            Incoming::Invalid => {}
        }
        if let Some(wake) = &reader.wake {
            wake.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, mpsc};
    use std::task::Wake;
    use std::time::Duration;

    use serde_json::json;
    use vmux_ecs::channel::{AsyncChannel, ChannelSender};

    use super::*;

    struct Harness {
        pending: crate::PendingReplies,
        reader: Reader,
        diagnostics: crate::DiagnosticsInbox,
        sent: mpsc::Receiver<Value>,
        apply_edits: AsyncChannel<ApplyEditInput>,
        logs: AsyncChannel<ServerLogInput>,
    }

    impl Harness {
        fn start() -> Self {
            let (outgoing, sent) = mpsc::sync_channel(64);
            let (apply_edit_tx, apply_edits) = ChannelSender::<ApplyEditInput>::unbounded();
            let (log_tx, logs) = ChannelSender::<ServerLogInput>::unbounded();
            let crate::DiagnosticsChannel {
                sender: diagnostics,
                inbox,
            } = crate::DiagnosticsChannel::default();
            let crate::PendingReplyChannel {
                sender: pending,
                inbox: pending_inbox,
            } = crate::PendingReplyChannel::default();
            let reader = Reader::from((
                pending_inbox,
                diagnostics,
                outgoing,
                ServerInputSender {
                    transport: None,
                    apply_edits: apply_edit_tx,
                    logs: log_tx,
                    server: None,
                },
                Path::new("/tmp/proj"),
                None,
            ));
            Self {
                pending,
                reader,
                diagnostics: inbox,
                sent,
                apply_edits,
                logs,
            }
        }

        fn dispatch(&mut self, message: Value) {
            let () = ServerResponder {
                reader: &mut self.reader,
                message,
            }
            .into();
        }

        fn reply_to(&mut self, msg: Value) -> Value {
            self.dispatch(msg);
            self.sent.try_recv().expect("a request must be answered")
        }

        fn with_response_wake(
            mut self,
            response: mpsc::Receiver<Value>,
            delivered: mpsc::Sender<Value>,
        ) -> Self {
            self.reader.wake = Some(Waker::from(Arc::new(ResponseWake {
                response: Mutex::new(response),
                delivered,
            })));
            self
        }
    }

    struct ResponseWake {
        response: Mutex<mpsc::Receiver<Value>>,
        delivered: mpsc::Sender<Value>,
    }

    impl Wake for ResponseWake {
        fn wake(self: Arc<Self>) {
            self.delivered
                .send(
                    self.response
                        .lock()
                        .unwrap()
                        .try_recv()
                        .expect("response published before wake"),
                )
                .unwrap();
        }
    }

    #[test]
    fn response_is_published_before_the_runner_is_woken() {
        let harness = Harness::start();
        let (sender, response) = mpsc::sync_channel(1);
        harness
            .pending
            .register
            .send(crate::PendingReplyEntry {
                id: 5,
                sender,
                active: Arc::new(AtomicBool::new(true)),
            })
            .unwrap();
        let (delivered, received) = mpsc::channel();
        let mut harness = harness.with_response_wake(response, delivered);
        harness.dispatch(json!({ "jsonrpc": "2.0", "id": 5, "result": "ready" }));
        assert_eq!(received.try_recv().unwrap()["result"], "ready");
        assert!(harness.reader.entries.is_empty());
    }

    #[test]
    fn publish_diagnostics_lands_in_outbox() {
        let mut h = Harness::start();
        h.dispatch(json!({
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
        let q = h.diagnostics.0.drain();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].path, PathBuf::from("/tmp/main.rs"));
        assert_eq!(q[0].diagnostics[0].message, "boom");
        assert_eq!(q[0].version, None);
        h.dispatch(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": "file:///tmp/main.rs", "version": 7, "diagnostics": [] }
        }));
        let versioned = h.diagnostics.0.drain();
        assert_eq!(versioned.len(), 1);
        assert_eq!(versioned[0].path, PathBuf::from("/tmp/main.rs"));
        assert_eq!(versioned[0].version, Some(7));
        assert!(versioned[0].diagnostics.is_empty());
    }

    #[test]
    fn response_routes_to_pending_sender() {
        let mut h = Harness::start();
        let (tx, rx) = mpsc::sync_channel(1);
        h.pending
            .register
            .send(crate::PendingReplyEntry {
                id: 7,
                sender: tx,
                active: Arc::new(AtomicBool::new(true)),
            })
            .unwrap();
        h.dispatch(json!({"jsonrpc": "2.0", "id": 7, "result": {}}));
        let got = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(got["id"], 7);
        assert!(h.reader.entries.is_empty(), "pending entry consumed");
    }

    #[test]
    fn unknown_notification_is_ignored() {
        let mut h = Harness::start();
        h.dispatch(json!({"method": "telemetry/event", "params": {}}));
        assert!(h.diagnostics.0.drain().is_empty());
        assert!(
            h.sent.try_recv().is_err(),
            "a notification is never answered"
        );
    }

    #[test]
    fn unknown_request_gets_method_not_found() {
        let mut h = Harness::start();
        let reply = h.reply_to(json!({"id": 4, "method": "window/showDocument", "params": {}}));
        assert_eq!(reply["id"], 4);
        assert_eq!(reply["error"]["code"], -32601);
    }

    #[test]
    fn register_capability_is_acknowledged() {
        let mut h = Harness::start();
        let reply = h.reply_to(json!({
            "id": 1, "method": "client/registerCapability", "params": {"registrations": []},
        }));
        assert!(reply["result"].is_null());
        assert!(reply.get("error").is_none(), "must not be an error");
    }

    #[test]
    fn workspace_folders_names_the_root() {
        let mut h = Harness::start();
        let reply = h.reply_to(json!({"id": 2, "method": "workspace/workspaceFolders"}));
        assert_eq!(reply["result"][0]["name"], "proj");
        assert_eq!(reply["result"][0]["uri"], "file:///tmp/proj");
    }

    #[test]
    fn configuration_answers_one_entry_per_requested_section() {
        let mut h = Harness::start();
        let reply = h.reply_to(json!({
            "id": 3,
            "method": "workspace/configuration",
            "params": {"items": [{"section": "rust-analyzer"}, {"section": "files"}]},
        }));
        assert_eq!(reply["result"], json!([null, null]));
    }

    #[test]
    fn apply_edit_reaches_the_world_unanswered() {
        let mut h = Harness::start();
        h.dispatch(json!({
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
        let mut h = Harness::start();
        let reply = h.reply_to(json!({"id": 9, "method": "workspace/applyEdit", "params": 7}));
        assert_eq!(reply["error"]["code"], -32602);
        assert!(
            h.apply_edits.try_recv().is_none(),
            "nothing reaches the world"
        );
    }

    #[test]
    fn log_messages_reach_the_world() {
        let mut h = Harness::start();
        h.dispatch(json!({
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
