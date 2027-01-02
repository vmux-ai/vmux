use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::{Arc, Mutex, mpsc};

use bevy_ecs::system::SystemState;
use lsp_types::ServerCapabilities;
use vmux_test::TestCorePlugins;

use super::*;

mod diagnostics;
mod requests;

type PendingMap = HashMap<i64, (mpsc::SyncSender<Value>, Arc<AtomicBool>)>;

#[derive(Clone, Debug)]
pub(super) struct Probe {
    outgoing_tx: mpsc::SyncSender<Value>,
    outgoing_rx: Arc<Mutex<mpsc::Receiver<Value>>>,
    pub(super) pending: PendingReplies,
    pending_inbox: Arc<Mutex<PendingReplyInbox>>,
    pending_entries: Arc<Mutex<PendingMap>>,
    canceled: Arc<Mutex<Vec<i64>>>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    pub(super) capabilities: ServerCapabilities,
    exited: Arc<AtomicBool>,
    next_id: Arc<AtomicI64>,
}

impl Default for Probe {
    fn default() -> Self {
        Self::with_capabilities(ServerCapabilities::default())
    }
}

impl Probe {
    pub(super) fn with_capabilities(capabilities: ServerCapabilities) -> Self {
        let (outgoing_tx, outgoing_rx) = mpsc::sync_channel(256);
        let PendingReplyChannel { sender, inbox } = PendingReplyChannel::default();
        Self {
            outgoing_tx,
            outgoing_rx: Arc::new(Mutex::new(outgoing_rx)),
            pending: sender,
            pending_inbox: Arc::new(Mutex::new(inbox)),
            pending_entries: Arc::new(Mutex::new(HashMap::new())),
            canceled: Arc::new(Mutex::new(Vec::new())),
            calls: Arc::new(Mutex::new(Vec::new())),
            capabilities,
            exited: Arc::new(AtomicBool::new(false)),
            next_id: Arc::new(AtomicI64::new(1)),
        }
    }

    pub(super) fn handle(&self) -> TransportHandle {
        TransportHandle::from((
            self.outgoing_tx.clone(),
            self.pending.clone(),
            self.next_id.clone(),
            self.capabilities.clone(),
            self.exited.clone(),
            None,
        ))
    }

    pub(super) fn transport(&self) -> Transport {
        Transport::from(self.handle())
    }

    fn drain(&self) {
        while let Ok(frame) = self.outgoing_rx.lock().unwrap().try_recv() {
            let method = frame
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            if method == "$/cancelRequest" {
                if let Some(id) = params.get("id").and_then(Value::as_i64) {
                    self.canceled.lock().unwrap().push(id);
                }
            } else {
                self.calls.lock().unwrap().push((method, params));
            }
        }
    }

    pub(super) fn calls(&self) -> Vec<(String, Value)> {
        self.drain();
        self.calls.lock().unwrap().clone()
    }

    pub(super) fn canceled(&self) -> Vec<i64> {
        self.drain();
        self.canceled.lock().unwrap().clone()
    }

    fn sync_pending(&self) {
        let inbox = self.pending_inbox.lock().unwrap();
        let mut pending = self.pending_entries.lock().unwrap();
        for entry in inbox.register.drain() {
            pending.insert(entry.id, (entry.sender, entry.active));
        }
        for canceled in inbox.cancel.drain() {
            pending.remove(&canceled);
        }
    }

    pub(super) fn pending_len(&self) -> usize {
        self.sync_pending();
        self.pending_entries.lock().unwrap().len()
    }

    pub(super) fn reply(&self, value: Value) {
        self.sync_pending();
        let mut pending = self.pending_entries.lock().unwrap();
        let min_id = *pending.keys().min().expect("pending LSP request");
        let (sender, _) = pending.remove(&min_id).expect("pending LSP request");
        sender.send(value).unwrap();
    }
}

impl DiagnosticsSender {
    pub(super) fn publish_fixture(&self, version: Option<i32>, message: &str) {
        let _ = DiagnosticsSent::from((
            self,
            ReceivedDiagnostics {
                path: "/shared.rs".into(),
                diagnostics: vec![lsp_types::Diagnostic {
                    message: message.into(),
                    ..Default::default()
                }],
                version,
                server: None,
                transport: None,
            },
        ));
    }
}

pub(super) struct Harness {
    pub(super) app: App,
    pub(super) roots: [Entity; 2],
    pub(super) servers: [Entity; 2],
    pub(super) owners: [Entity; 2],
    pub(super) probes: [Probe; 2],
}

impl Harness {
    pub(super) fn diagnostics(&mut self, root: usize) -> DiagnosticsSender {
        let DiagnosticsChannel { sender, inbox } = DiagnosticsChannel::default();
        self.app
            .world_mut()
            .spawn((Name::new("Diagnostics fixture"), inbox));
        DiagnosticsSender {
            server: Some(self.servers[root]),
            transport: Some(
                self.app
                    .world()
                    .get::<Transport>(self.servers[root])
                    .unwrap()
                    .identity,
            ),
            ..sender
        }
    }

    pub(super) fn reopen(&mut self, root: usize, text: &str) {
        let owner = self.owners[root];
        if let Some(binding) = self.app.world().get::<DocumentBinding>(owner) {
            let previous = binding.0;
            self.app.world_mut().entity_mut(previous).despawn();
        }
        let transport = self
            .app
            .world()
            .get::<Transport>(self.servers[root])
            .unwrap()
            .clone();
        let _ = WireNotificationSent::from((&*transport, "file:///shared.rs", "rust", 1, text));
        let document = self
            .app
            .world_mut()
            .spawn((
                Document { version: 1 },
                DocumentPath("/shared.rs".into()),
                ChildOf(self.servers[root]),
            ))
            .id();
        self.app
            .world_mut()
            .entity_mut(owner)
            .insert(DocumentBinding(document));
    }

    pub(super) fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, LspPlugin));
        let mut roots = Vec::new();
        let mut servers = Vec::new();
        let mut owners = Vec::new();
        let mut probes = Vec::new();
        for directory in ["/one", "/two"] {
            let root = app
                .world_mut()
                .spawn((Root, vmux_ecs::Cwd(directory.into())))
                .id();
            let probe = Probe::with_capabilities(ServerCapabilities {
                definition_provider: Some(lsp_types::OneOf::Left(true)),
                ..Default::default()
            });
            let server = app
                .world_mut()
                .spawn((
                    Server,
                    ServerKey {
                        root: directory.into(),
                        command: "server".into(),
                        ..Default::default()
                    },
                    probe.transport(),
                    ChildOf(root),
                ))
                .id();
            let document = app
                .world_mut()
                .spawn((
                    Document { version: 1 },
                    DocumentPath("/shared.rs".into()),
                    ChildOf(server),
                ))
                .id();
            let owner = app.world_mut().spawn(DocumentBinding(document)).id();
            roots.push(root);
            servers.push(server);
            owners.push(owner);
            probes.push(probe);
        }
        Self {
            app,
            roots: roots.try_into().unwrap(),
            servers: servers.try_into().unwrap(),
            owners: owners.try_into().unwrap(),
            probes: probes.try_into().unwrap(),
        }
    }

    pub(super) fn request(&mut self, root: usize) -> Entity {
        self.request_from(self.owners[root])
    }

    pub(super) fn request_from(&mut self, owner: Entity) -> Entity {
        let mut state = SystemState::<Lookup>::new(self.app.world_mut());
        let request = state
            .get_mut(self.app.world_mut())
            .unwrap()
            .request(
                owner,
                Path::new("/shared.rs"),
                "textDocument/definition",
                serde_json::json!({}),
            )
            .unwrap();
        self.app
            .world_mut()
            .spawn(PendingCallBundle::from(request))
            .id()
    }
}
