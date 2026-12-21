use std::sync::{Arc, Mutex};

use lsp_types::ServerCapabilities;

use super::*;

mod diagnostics;
mod requests;

#[derive(Clone, Debug, Default)]
pub(super) struct Probe {
    pub(super) pending: Arc<Mutex<Vec<crossbeam_channel::Sender<Value>>>>,
    pub(super) canceled: Arc<Mutex<Vec<i64>>>,
    pub(super) calls: Arc<Mutex<Vec<(String, Value)>>>,
    pub(super) capabilities: ServerCapabilities,
}

impl Probe {
    pub(super) fn reply(&self, value: Value) {
        self.pending.lock().unwrap()[0].send(value).unwrap();
    }
}

impl DiagnosticsSender {
    pub(super) fn publish_fixture(&self, version: Option<i32>, message: &str) {
        self.send(ReceivedDiagnostics {
            path: "/shared.rs".into(),
            diagnostics: vec![lsp_types::Diagnostic {
                message: message.into(),
                ..Default::default()
            }],
            version,
            server: None,
            transport: None,
        });
    }
}

impl TransportIo for Probe {
    fn request(&self, method: &str, params: Value) -> WireReply {
        self.calls.lock().unwrap().push((method.into(), params));
        let (sender, receiver) = crossbeam_channel::unbounded();
        let mut pending = self.pending.lock().unwrap();
        pending.push(sender);
        WireReply::new(pending.len() as i64, receiver)
    }

    fn notify(&self, method: &str, params: Value) {
        self.calls.lock().unwrap().push((method.into(), params));
    }

    fn cancel(&self, id: i64) {
        self.canceled.lock().unwrap().push(id);
    }

    fn capabilities(&self) -> &ServerCapabilities {
        &self.capabilities
    }

    fn exited(&self) -> bool {
        false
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
        let (sender, inbox) = DiagnosticsSender::channel();
        self.app
            .world_mut()
            .spawn((Name::new("Diagnostics fixture"), inbox));
        sender.scoped(self.servers[root]).with_transport(
            self.app
                .world()
                .get::<Transport>(self.servers[root])
                .unwrap()
                .identity,
        )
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
        TransportClient(&transport).did_open("file:///shared.rs", "rust", 1, text);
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
            .insert(DocumentBinding::new(document));
    }

    pub(super) fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            LspPlugin,
        ));
        let mut roots = Vec::new();
        let mut servers = Vec::new();
        let mut owners = Vec::new();
        let mut probes = Vec::new();
        for directory in ["/one", "/two"] {
            let root = app
                .world_mut()
                .spawn((Root, vmux_ecs::Cwd(directory.into())))
                .id();
            let probe = Probe {
                capabilities: ServerCapabilities {
                    definition_provider: Some(lsp_types::OneOf::Left(true)),
                    ..Default::default()
                },
                ..Default::default()
            };
            let server = app
                .world_mut()
                .spawn((
                    Server,
                    ServerKey::new(directory, "server"),
                    Transport::new(probe.clone()),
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
            let owner = app.world_mut().spawn(DocumentBinding::new(document)).id();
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
        let mut state = bevy_ecs::system::SystemState::<Lookup>::new(self.app.world_mut());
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
        self.app.world_mut().spawn(request.bundle()).id()
    }
}
