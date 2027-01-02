use std::env::{self, consts::EXE_SUFFIX};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::system::SystemState;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::{FileLine, FoldGutter, StyledSpan};
use vmux_ecs::OperationBundle;
use vmux_lsp::{
    DocumentBinding, DocumentPath, Lookup, Root as WorkspaceRoot, Server, ServerBinding, Transport,
    lsp_types,
};
use vmux_manifest::manifest::ManifestPlugin;

use super::dispatch::RequestsPlugin;
use super::offers::CodeActionsPlugin;
use super::reporting::DiagnosticsPlugin;
use super::*;
use crate::EditorSettings;
use crate::edit::EditMode;
use crate::edit::highlight_cache::HighlightCache;
use crate::host::editor::{Edit, EditorBundle, FileView};
use crate::host::keymap::EditorKeymap;
use crate::lsp::manager_page::PackageInstallRequest;
use crate::lsp::registry;
use crate::lsp::server_request::ServerRequestPlugin;
use crate::lsp::{LspDiagnosticsInbox, LspDiagnosticsSender, OpenDoc, PathDiagnostics};

pub(crate) struct DocumentFixture {
    pub(crate) document: Entity,
    pub(crate) server: Entity,
}

impl DocumentFixture {
    pub(crate) fn replace_transport(&self, world: &mut World) -> uuid::Uuid {
        let transport =
            ProbeTransport::transport(Default::default(), lsp_types::ServerCapabilities::default())
                .0;
        let identity = transport.identity;
        world.entity_mut(self.server).insert(transport);
        identity
    }

    pub(crate) fn synced_to(&self, world: &mut World, owner: Entity, source: &Self) {
        let protocol_version = world.get::<OpenDoc>(self.document).unwrap().version;
        world.entity_mut(self.document).remove::<OpenDoc>().insert((
            ChildOf(source.server),
            OpenDoc {
                version: protocol_version,
            },
        ));
        let version = Edit::read(world, owner).unwrap().core.revision.content;
        world.entity_mut(owner).insert((
            ServerBinding(source.server),
            LspSynced(version, protocol_version),
        ));
    }

    pub(crate) fn open(world: &mut World, owner: Entity, path: &Path, version: i32) -> Self {
        let directory = path
            .parent()
            .unwrap()
            .join(format!("scope-{}", owner.index()));
        let root = world
            .spawn((WorkspaceRoot, vmux_ecs::Cwd(directory.clone())))
            .id();
        let key = ServerKey {
            root: directory,
            command: "fixture-server".into(),
            ..Default::default()
        };
        let transport = ProbeTransport::transport(Default::default(), Default::default()).0;
        let server = world
            .spawn((Server, key.clone(), transport, ChildOf(root)))
            .id();
        let document = world
            .spawn((
                DocumentPath(path.into()),
                OpenDoc { version },
                ChildOf(server),
            ))
            .id();
        world
            .entity_mut(owner)
            .insert((DocumentBinding(document), ServerBinding(server)));
        Self { document, server }
    }

    pub(crate) fn origin(&self, world: &mut World, owner: Entity, path: &Path) -> LspOrigin {
        let mut state =
            SystemState::<(Lookup, Query<SnapshotView>, Query<OpenDocParent>)>::new(world);
        let (stamp, snapshot) = {
            let (lookup, views, documents) = state.get_mut(world).unwrap();
            let row = views.get(owner).unwrap();
            assert!(!row.unsent);
            let core = lookup.document(owner, path).unwrap();
            if let Some(synced) = row.synced {
                assert_eq!(synced.1, core.version);
            }
            let stamp = RequestStamp {
                core,
                buffer: row.editor.core.revision.content,
            };
            let snapshot = CapturedBuffers::from((stamp.core.server, &views, &documents)).0;
            (stamp, snapshot)
        };
        let operation = world
            .spawn((OperationBundle::try_new("lsp.test.edit").unwrap(), snapshot))
            .id();
        LspOrigin {
            owner,
            stamp,
            operation: Some(operation),
        }
    }
}

struct RequestFixture {
    app: App,
    server: Entity,
    document: Entity,
    view: Entity,
    key: ServerKey,
    replies_tx: vmux_lsp::PendingReplies,
    replies: vmux_lsp::PendingReplyInbox,
}

struct ProbeTransport;

impl ProbeTransport {
    fn transport(
        replies: vmux_lsp::PendingReplies,
        capabilities: lsp_types::ServerCapabilities,
    ) -> (Transport, Arc<Mutex<mpsc::Receiver<serde_json::Value>>>) {
        let (outgoing_tx, outgoing_rx) = mpsc::sync_channel(256);
        let outgoing_rx = Arc::new(Mutex::new(outgoing_rx));
        let handle = vmux_lsp::TransportHandle::from((
            outgoing_tx,
            replies,
            Arc::new(AtomicI64::new(1)),
            capabilities,
            Arc::new(AtomicBool::new(false)),
            Some(outgoing_rx.clone() as Arc<dyn Send + Sync>),
        ));
        (Transport::from(handle), outgoing_rx)
    }
}

struct DiagnosticFixture {
    app: App,
    sender: LspDiagnosticsSender,
    servers: [Entity; 2],
    documents: [Entity; 2],
    views: [Entity; 2],
}

struct RestartFixture {
    app: App,
    _directory: vmux_test::TempDir,
    roots: [PathBuf; 2],
    views: [Entity; 2],
}

impl RestartFixture {
    fn new() -> Self {
        let directory = vmux_test::TempDir::new("vmux-ed-lsp-restart").unwrap();
        let executable = env::current_exe().unwrap();
        let dependencies = executable.parent().expect("test executable directory");
        assert_eq!(
            dependencies.file_name().unwrap(),
            "deps",
            "unexpected Cargo test artifact layout"
        );
        let server = dependencies
            .parent()
            .unwrap()
            .join(format!("vmux_mock_lsp{}", EXE_SUFFIX));
        assert!(
            server.is_file(),
            "missing Rust LSP fixture; run cargo test --locked -p vmux_editor host::lsp::manager::tests without --lib"
        );
        let mut settings = EditorSettings::default();
        settings.lsp.servers.insert("rs".into(), serde_json::from_value(serde_json::json!({
            "command": server, "args": ["--record"], "language_id": "rust", "root_markers": [".git"]
        })).unwrap());
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_test::TestCorePlugins,
            vmux_job::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ServerRequestPlugin,
            vmux_lsp::LspPlugin,
            ManagerPlugin,
        ))
        .insert_non_send(Browsers::default())
        .add_message::<PackageInstallRequest>();
        app.world_mut().spawn(settings);
        app.add_plugins(registry::RegistryPlugin::<crate::Feature>::default());
        let roots = [directory.path().join("one"), directory.path().join("two")];
        let mut views = Vec::new();
        for root in &roots {
            fs::create_dir(root).unwrap();
            fs::create_dir(root.join(".git")).unwrap();
            let path = root.join("main.rs");
            fs::write(&path, "disk text\n").unwrap();
            views.push(
                app.world_mut()
                    .spawn((
                        FileView { path: path.clone() },
                        EditorBundle::from((
                            crate::edit::Document::from((
                                path.clone(),
                                "Rust".into(),
                                "disk text\n",
                                EditMode::Normal,
                            )),
                            HighlightCache::from((path.as_path(), true, true)),
                            crate::fold::FoldState::default(),
                        )),
                    ))
                    .id(),
            );
        }
        Self {
            app,
            _directory: directory,
            roots,
            views: views.try_into().unwrap(),
        }
    }

    fn message(&mut self, root: usize, method: &str, count: usize) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.update();
            match fs::read_to_string(self.roots[root].join("lsp-wire.jsonl")) {
                Ok(records) => {
                    let mut found = Vec::new();
                    for record in records.lines() {
                        let value: serde_json::Value = serde_json::from_str(record).unwrap();
                        if value["method"] == method {
                            found.push(value);
                        }
                    }
                    if found.len() >= count {
                        return found.pop().unwrap();
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => panic!("wire recording: {error}"),
            }
            assert!(
                Instant::now() < deadline,
                "missing {method} message {count} from root {root}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

mod diagnostics;
mod documents;
mod requests;

impl DiagnosticFixture {
    fn fline(no: u32, text: &str) -> FileLine {
        FileLine {
            line_no: no,
            fold: FoldGutter::None,
            spans: vec![StyledSpan {
                text: text.into(),
                fg: [0, 0, 0],
                bold: false,
                italic: false,
            }],
            indent_levels: 0,
        }
    }

    fn diag(l0: u32, c0: u32, l1: u32, c1: u32, sev: i32, msg: &str) -> lsp_types::Diagnostic {
        let severity = match sev {
            1 => lsp_types::DiagnosticSeverity::ERROR,
            2 => lsp_types::DiagnosticSeverity::WARNING,
            3 => lsp_types::DiagnosticSeverity::INFORMATION,
            _ => lsp_types::DiagnosticSeverity::HINT,
        };
        lsp_types::Diagnostic {
            range: lsp_types::Range {
                start: lsp_types::Position {
                    line: l0,
                    character: c0,
                },
                end: lsp_types::Position {
                    line: l1,
                    character: c1,
                },
            },
            severity: Some(severity),
            message: msg.into(),
            source: Some("rustc".into()),
            ..Default::default()
        }
    }

    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            vmux_lsp::LspPlugin,
            DiagnosticsPlugin,
        ))
        .insert_non_send(Browsers::default());
        let vmux_lsp::DiagnosticsChannel { sender, inbox } =
            vmux_lsp::DiagnosticsChannel::default();
        let (_, lint_rx) = ChannelSender::unbounded();
        app.world_mut().spawn(inbox);
        app.world_mut()
            .spawn(crate::lsp::LintDiagnosticsInbox(lint_rx.0));
        let path = PathBuf::from("/workspace/shared.rs");
        let mut servers = Vec::new();
        let mut documents = Vec::new();
        let mut views = Vec::new();
        for root in ["/workspace/one", "/workspace/two"] {
            let owner = app
                .world_mut()
                .spawn((WorkspaceRoot, vmux_ecs::Cwd(root.into())))
                .id();
            let key = ServerKey {
                root: root.into(),
                command: "test-server".into(),
                ..Default::default()
            };
            let server = app
                .world_mut()
                .spawn((Server, key.clone(), ChildOf(owner)))
                .id();
            app.world_mut().entity_mut(server).insert(
                ProbeTransport::transport(
                    Default::default(),
                    lsp_types::ServerCapabilities::default(),
                )
                .0,
            );
            let document = app
                .world_mut()
                .spawn((
                    DocumentPath(path.clone()),
                    OpenDoc { version: 1 },
                    ChildOf(server),
                ))
                .id();
            let core = crate::edit::Document::from((
                path.clone(),
                "Rust".into(),
                "fn x() {}\n",
                EditMode::Normal,
            ));
            let view = app
                .world_mut()
                .spawn((
                    FileView { path: path.clone() },
                    EditorBundle::from((
                        core,
                        HighlightCache::from((path.as_path(), true, true)),
                        crate::fold::FoldState::default(),
                    )),
                    DocumentBinding(document),
                    ServerBinding(server),
                ))
                .id();
            servers.push(server);
            documents.push(document);
            views.push(view);
        }
        Self {
            app,
            sender,
            servers: servers.try_into().unwrap(),
            documents: documents.try_into().unwrap(),
            views: views.try_into().unwrap(),
        }
    }

    fn queue(&self, source: usize, version: Option<i32>, message: &str) {
        let scoped = LspDiagnosticsSender {
            server: Some(self.servers[source]),
            transport: Some(
                self.app
                    .world()
                    .get::<Transport>(self.servers[source])
                    .unwrap()
                    .identity,
            ),
            ..self.sender.clone()
        };
        let _ = vmux_lsp::DiagnosticsSent::from((
            &scoped,
            PathDiagnostics {
                path: "/workspace/shared.rs".into(),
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

    fn publish(&mut self, source: usize, version: Option<i32>, message: &str) {
        self.queue(source, version, message);
        self.app.update();
    }

    fn message(&self, view: usize) -> Option<&str> {
        let binding = self.app.world().get::<DocumentBinding>(self.views[view])?;
        self.app
            .world()
            .get::<vmux_lsp::Diagnostics>(binding.0)
            .and_then(|diagnostics| diagnostics.0.first())
            .map(|diagnostic| diagnostic.message.as_str())
    }
}

impl RequestFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            vmux_lsp::LspPlugin,
            RequestsPlugin,
            CodeActionsPlugin,
        ))
        .insert_non_send(Browsers::default());
        let root = app
            .world_mut()
            .spawn((WorkspaceRoot, vmux_ecs::Cwd("/workspace".into())))
            .id();
        let key = ServerKey {
            root: "/workspace".into(),
            command: "test-server".into(),
            ..Default::default()
        };
        let vmux_lsp::PendingReplyChannel {
            sender: replies_tx,
            inbox: replies,
        } = vmux_lsp::PendingReplyChannel::default();
        let server = app
            .world_mut()
            .spawn((
                Server,
                key.clone(),
                ChildOf(root),
                ProbeTransport::transport(
                    replies_tx.clone(),
                    lsp_types::ServerCapabilities {
                        definition_provider: Some(lsp_types::OneOf::Left(true)),
                        ..Default::default()
                    },
                )
                .0,
            ))
            .id();
        let document = app
            .world_mut()
            .spawn((
                DocumentPath("/workspace/file.rs".into()),
                OpenDoc { version: 1 },
                ChildOf(server),
            ))
            .id();
        let view = app
            .world_mut()
            .spawn((
                DocumentBinding(document),
                ServerBinding(server),
                FileView {
                    path: "/workspace/file.rs".into(),
                },
                EditorBundle::from((
                    crate::edit::Document::from((
                        "/workspace/file.rs".into(),
                        "Rust".into(),
                        "fn x() {}\n",
                        EditMode::Normal,
                    )),
                    HighlightCache::from((Path::new("/workspace/file.rs"), true, true)),
                    crate::fold::FoldState::default(),
                )),
            ))
            .id();
        Self {
            app,
            server,
            document,
            view,
            key,
            replies_tx,
            replies,
        }
    }

    fn pending(&mut self) -> (Entity, mpsc::SyncSender<serde_json::Value>) {
        let buffer = Edit::read(self.app.world(), self.view)
            .unwrap()
            .core
            .revision
            .content;
        let (buffers, request) = {
            let mut state = SystemState::<(Lookup, Query<SnapshotView>, Query<OpenDocParent>)>::new(
                self.app.world_mut(),
            );
            let (lookup, views, documents) = state.get_mut(self.app.world_mut()).unwrap();
            (
                CapturedBuffers::from((self.server, &views, &documents)).0,
                lookup
                    .request(
                        self.view,
                        Path::new("/workspace/file.rs"),
                        "textDocument/definition",
                        serde_json::json!({}),
                    )
                    .unwrap(),
            )
        };
        let sender = {
            let entry = self
                .replies
                .register
                .drain()
                .into_iter()
                .max_by_key(|entry| entry.id)
                .unwrap();
            entry.active.store(false, Ordering::Release);
            entry.sender
        };
        let mut lookup = SystemState::<Lookup>::new(self.app.world_mut());
        let core = lookup
            .get_mut(self.app.world_mut())
            .unwrap()
            .document(self.view, Path::new("/workspace/file.rs"))
            .unwrap();
        let entity = self
            .app
            .world_mut()
            .spawn((
                vmux_lsp::PendingCallBundle::from(request),
                buffers,
                LspRequestOperation {
                    target: self.view,
                    kind: ReqKind::Definition,
                    stamp: RequestStamp { core, buffer },
                },
            ))
            .id();
        (entity, sender)
    }

    fn accept(&mut self) -> Entity {
        let (entity, sender) = self.pending();
        sender.send(serde_json::json!({ "result": { "uri": "file:///workspace/target.rs", "range": { "start": { "line": 3, "character": 2 }, "end": { "line": 3, "character": 5 } } } })).unwrap();
        entity
    }
}
