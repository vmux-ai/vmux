use super::{LspDiagnostics, LspDocumentChangeRequest};
use crate::host::highlight::Highlighter;
use crate::host::markdown::ParsedNote;
use crate::lsp::OpenDoc;
use crate::lsp::client::ServerClient;
use crate::lsp::registry::ServerSpec;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::event::EditorCapability;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{JobPlugin, JobRequest, JobResult, JobSet};
use vmux_lsp::{
    DocumentBinding, DocumentPath, LaunchServer, Root as WorkspaceRoot, Server, ServerBinding,
    ServerCompleted, ServerFailure, StartServer, Stopped,
};
use vmux_path::PathIdentity;
use vmux_setting::AppSettings;

use super::{
    DocumentPhase, DocumentSet, LspContext, LspInitialized, LspManager, LspOpened,
    LspServerStartTask, LspSynced, RequestStamp, StartJob,
};
use crate::host::editor::{EditReadOnly, FileView};
use crate::host::language::LspEditDirty;
use crate::lsp::ServerKey;
use crate::lsp::registry::LspRegistry;
use crate::lsp::store;

pub(super) struct ServersPlugin;

impl Plugin for ServersPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<StartJob>::default())
            .configure_sets(Update, vmux_lsp::Set::Servers.after(JobSet::Apply))
            .add_systems(
                Update,
                finish_server_starts
                    .after(JobSet::Apply)
                    .before(vmux_lsp::Set::Servers),
            )
            .add_systems(
                Update,
                launch_servers
                    .after(vmux_lsp::Set::Servers)
                    .before(DocumentSet),
            )
            .add_systems(
                Update,
                (
                    refresh_bindings,
                    sync_ready_buffers,
                    prepare_servers,
                    open_documents,
                )
                    .chain()
                    .after(vmux_lsp::Set::Servers)
                    .before(vmux_lsp::Set::Documents)
                    .after(JobSet::Apply),
            )
            .add_systems(
                Update,
                (acknowledge_documents, refresh_metadata, initialize_views)
                    .chain()
                    .in_set(DocumentPhase::Sync),
            );
    }
}

impl LspManager<'_, '_> {
    pub(super) fn request_stamp(&self, owner: Entity, path: &Path) -> Option<RequestStamp> {
        if self.unsent.contains(owner) {
            return None;
        }
        let core = self.lookup.document(owner, path)?;
        if self
            .synced
            .get(owner)
            .is_ok_and(|synced| synced.1 != core.version)
        {
            return None;
        }
        Some(RequestStamp {
            core,
            buffer: self.editors.get(owner).ok()?.1.core.content_version(),
        })
    }

    pub(crate) fn document_version(&self, path: &Path) -> Option<i32> {
        self.document(path).map(|doc| doc.version)
    }

    pub(crate) fn document_version_from(&self, server: Option<Entity>, path: &Path) -> Option<i32> {
        let Some(server) = server else {
            return self.document_version(path);
        };
        self.servers.get(server).ok()?;
        let target = PathIdentity::resolve(path);
        let mut found = None;
        for (_, candidate, document, parent) in &self.documents {
            if parent.parent() != server || PathIdentity::resolve(&candidate.0) != target {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(document.version);
        }
        found
    }

    pub(super) fn menu_capabilities(&self, owner: Entity, path: &Path) -> Vec<EditorCapability> {
        let Some(key) = self.document_key_for(owner, path) else {
            return Vec::new();
        };
        let Some(client) = self.client(key) else {
            return Vec::new();
        };
        let offered = [
            (
                EditorCapability::GotoDeclaration,
                "textDocument/declaration",
            ),
            (
                EditorCapability::GotoTypeDefinition,
                "textDocument/typeDefinition",
            ),
            (
                EditorCapability::GotoImplementation,
                "textDocument/implementation",
            ),
            (EditorCapability::Rename, "textDocument/rename"),
            (EditorCapability::FormatDocument, "textDocument/formatting"),
            (
                EditorCapability::FormatSelection,
                "textDocument/rangeFormatting",
            ),
            (EditorCapability::CodeAction, "textDocument/codeAction"),
        ];
        let mut operations = Vec::new();
        for (operation, method) in offered {
            if vmux_lsp::TransportClient(client).provides(method) {
                operations.push(operation);
            }
        }
        operations
    }

    pub fn semantic_legend(&self, key: &ServerKey) -> Option<crate::lsp::semantic::SemanticLegend> {
        crate::lsp::semantic::SemanticLegend::from_capabilities(
            vmux_lsp::TransportClient(self.client(key)?).capabilities(),
        )
    }
}

fn launch_servers(
    mut launches: MessageReader<LaunchServer>,
    context: Query<&LspContext>,
    operations: Query<&OperationState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for launch in launches.read() {
        if !matches!(
            operations.get(launch.operation),
            Ok(OperationState::Pending | OperationState::Running)
        ) {
            continue;
        }
        let Ok(context) = context.single() else {
            continue;
        };
        let key = &launch.key;
        let spec = ServerSpec::new(
            key.command.clone(),
            key.arguments.clone(),
            String::new(),
            Vec::new(),
        );
        commands.entity(launch.operation).insert((
            LspServerStartTask(launch.clone()),
            JobRequest(StartJob {
                spec,
                root: key.root.clone(),
                diagnostics: context.diagnostics.scoped(launch.server),
                inputs: crate::lsp::server_request::ServerInputSender {
                    server: Some(launch.server),
                    ..context.inputs.clone()
                },
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            }),
        ));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn finish_server_starts(
    mut starts: Query<(Entity, &LspServerStartTask, &mut JobResult<StartJob>)>,
    mut commands: Commands,
) {
    for (entity, start, mut result) in &mut starts {
        let value = std::mem::replace(&mut result.0, Err("startup result consumed".into()));
        let transport = match value {
            Ok(value) => value.map(ServerClient::into_transport),
            Err(error) => Err(error),
        };
        commands
            .entity(entity)
            .insert(ServerCompleted::new(start.0.clone(), transport))
            .remove::<(LspServerStartTask, JobResult<StartJob>)>();
    }
}

fn refresh_bindings(
    views: Query<(
        Entity,
        &FileView,
        Option<&DocumentBinding>,
        Option<&ServerBinding>,
    )>,
    documents: Query<&DocumentPath>,
    servers: Query<(), With<Server>>,
    mut commands: Commands,
) {
    for (entity, view, document, server) in &views {
        let stale_document = document.is_some_and(|binding| {
            !documents
                .get(binding.0)
                .is_ok_and(|path| path.0 == view.path)
        });
        let stale_server = server.is_some_and(|binding| !servers.contains(binding.0));
        if stale_document || stale_server {
            commands.entity(entity).remove::<(
                DocumentBinding,
                ServerBinding,
                LspOpened,
                LspInitialized,
                LspDiagnostics,
            )>();
        }
    }
}

type UnavailableServers<'w, 's> =
    Query<'w, 's, (&'static ServerKey, Has<Stopped>), Or<(With<ServerFailure>, With<Stopped>)>>;

#[derive(SystemParam)]
struct ServerAvailability<'w, 's> {
    states: UnavailableServers<'w, 's>,
}

impl ServerAvailability<'_, '_> {
    fn failed(&self, key: &ServerKey) -> bool {
        self.states
            .iter()
            .any(|(candidate, stopped)| !stopped && candidate == key)
    }

    fn stopped(&self, key: &ServerKey) -> bool {
        self.states
            .iter()
            .any(|(candidate, stopped)| stopped && candidate == key)
    }
}

fn prepare_servers(
    q: Query<(Entity, &FileView, EditReadOnly), Without<LspOpened>>,
    availability: ServerAvailability,
    registry: Single<&LspRegistry>,
    settings: Res<AppSettings>,
    manager: LspManager,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let overrides = LspManager::server_overrides(&settings);
    let mut pending_roots = Vec::<(PathBuf, Entity)>::new();
    let mut pending_servers = Vec::<(ServerKey, Entity)>::new();
    for (entity, view, _) in &q {
        let Some(extension) = view
            .path
            .extension()
            .and_then(|extension| extension.to_str())
        else {
            commands.entity(entity).insert(LspOpened);
            continue;
        };
        let Some(mut spec) =
            crate::lsp::registry::LspRegistryOps(&registry).server(extension, &overrides)
        else {
            commands.entity(entity).insert(LspOpened);
            continue;
        };
        match store::PackageStore::at(vmux_ecs::profile::ProfilePaths::current().lsp())
            .resolve_command(&spec.command)
        {
            store::Resolution::Managed(path) => spec.command = path.to_string_lossy().into_owned(),
            store::Resolution::OnPath => {}
            store::Resolution::Missing => {
                commands.entity(entity).insert(LspOpened);
                continue;
            }
        }
        let root = spec.workspace_root(view.path.parent().unwrap_or(&view.path));
        let key = ServerKey::new(&root, &spec.command).with_arguments(spec.args.clone());
        commands
            .entity(entity)
            .insert(DocumentLanguage(spec.language_id));
        let existing = manager.server_entity(&key);
        if let Some(server) = existing {
            commands.entity(entity).insert(ServerBinding::new(server));
        }
        if availability.failed(&key) {
            commands.entity(entity).insert(LspOpened);
            continue;
        }
        if availability.stopped(&key) {
            continue;
        }
        if existing.is_some() {
            continue;
        }
        let mut pending = None;
        for (candidate, server) in &pending_servers {
            if *candidate == key {
                pending = Some(*server);
                break;
            }
        }
        if let Some(server) = pending {
            commands.entity(entity).insert(ServerBinding::new(server));
        } else if manager.server_entity(&key).is_none() {
            let owner = manager
                .roots
                .iter()
                .find_map(|(candidate, directory)| (directory.0 == root).then_some(candidate))
                .or_else(|| {
                    pending_roots.iter().find_map(|(directory, candidate)| {
                        (*directory == root).then_some(*candidate)
                    })
                })
                .unwrap_or_else(|| {
                    let owner = commands
                        .spawn((
                            WorkspaceRoot,
                            vmux_ecs::Cwd(root.clone()),
                            Name::new(root.to_string_lossy().into_owned()),
                        ))
                        .id();
                    pending_roots.push((root.clone(), owner));
                    owner
                });
            let server = commands
                .spawn((
                    Server,
                    StartServer,
                    key.clone(),
                    ChildOf(owner),
                    Name::new(format!("Starting LSP server {}", spec.command)),
                ))
                .id();
            commands.entity(entity).insert(ServerBinding::new(server));
            pending_servers.push((key.clone(), server));
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

#[derive(Component)]
struct DocumentLanguage(String);

fn open_documents(
    views: Query<
        (
            Entity,
            &FileView,
            EditReadOnly,
            &ServerBinding,
            &DocumentLanguage,
        ),
        Without<LspOpened>,
    >,
    servers: Query<&ServerKey, With<Server>>,
    availability: ServerAvailability,
    manager: LspManager,
    mut commands: Commands,
) {
    for (entity, view, editor, binding, language) in &views {
        let Ok(key) = servers.get(binding.0) else {
            continue;
        };
        if availability.failed(key) || availability.stopped(key) {
            continue;
        }
        if manager.client(key).is_none() || editor.core.buffer.path != view.path {
            continue;
        }
        if editor.core.buffer.rope.len_bytes() as u64 > Highlighter::MAX_HIGHLIGHT_BYTES {
            commands.entity(entity).insert(LspOpened);
            continue;
        }
        commands.entity(entity).insert(vmux_lsp::OpenDocument {
            server: binding.0,
            path: view.path.clone(),
            language: language.0.clone(),
            text: crate::host::edit::buffer::TextBufferOps(editor.core.buffer).text(),
            revision: Some(editor.core.content_version()),
        });
    }
}

fn acknowledge_documents(
    views: Query<(Entity, &FileView, EditReadOnly, &vmux_lsp::DocumentApplied)>,
    lookup: vmux_lsp::Lookup,
    mut commands: Commands,
) {
    for (owner, view, editor, applied) in &views {
        if applied.revision == Some(editor.core.content_version())
            && lookup.document(owner, &view.path).is_some_and(|stamp| {
                stamp.document == applied.document && stamp.version == applied.version
            })
        {
            let path = PathIdentity::resolve(&view.path).into_path_buf();
            if path == view.path {
                commands
                    .entity(applied.document)
                    .remove::<vmux_lsp::DiagnosticPath>();
            } else {
                commands
                    .entity(applied.document)
                    .insert(vmux_lsp::DiagnosticPath(path));
            }
            commands.entity(owner).insert((
                LspOpened,
                LspSynced(editor.core.content_version(), applied.version),
            ));
        }
        commands.entity(owner).remove::<vmux_lsp::DocumentApplied>();
    }
}

fn refresh_metadata(
    views: Query<(Entity, &DocumentBinding, &LspInitialized)>,
    documents: Query<&OpenDoc>,
    mut commands: Commands,
) {
    for (owner, binding, initialized) in &views {
        if !documents
            .get(binding.0)
            .is_ok_and(|document| document.version == initialized.0)
        {
            commands.entity(owner).remove::<LspInitialized>();
        }
    }
}

type UninitializedViews = (
    With<DocumentBinding>,
    Without<LspInitialized>,
    Without<LspEditDirty>,
);

type SyncReadyViews<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static FileView, EditReadOnly, &'static LspSynced),
    (With<DocumentBinding>, Without<LspEditDirty>),
>;

fn sync_ready_buffers(
    views: SyncReadyViews,
    focused: Query<(), With<vmux_ecs::KeyboardOwner>>,
    lookup: vmux_lsp::Lookup,
    mut requests: MessageWriter<LspDocumentChangeRequest>,
) {
    for (owner, view, editor, synced) in &views {
        let current = lookup.document(owner, &view.path);
        let refocused =
            focused.contains(owner) && current.is_some_and(|stamp| stamp.version != synced.1);
        if (synced.0 == editor.core.content_version() && !refocused)
            || editor.core.buffer.path != view.path
        {
            continue;
        }
        requests.write(LspDocumentChangeRequest {
            owner,
            path: view.path.clone(),
            text: crate::host::edit::buffer::TextBufferOps(editor.core.buffer).text(),
            revision: Some(editor.core.content_version()),
        });
    }
}

fn initialize_views(
    views: Query<(Entity, &FileView, EditReadOnly, &LspSynced), UninitializedViews>,
    manager: LspManager,
    mut commands: Commands,
) {
    for (entity, fv, editor, synced) in &views {
        if synced.0 != editor.core.content_version()
            || manager.request_stamp(entity, &fv.path).is_none()
        {
            continue;
        }
        if let Some(request) = manager.folding_range(entity, &fv.path) {
            commands.spawn(request.bundle());
        }
        if let Some(request) = manager.semantic_tokens(entity, &fv.path) {
            commands.spawn(request.bundle());
        }
        if !ParsedNote::supports(&fv.path)
            && let Some(request) = manager.document_symbol(entity, &fv.path)
        {
            commands.spawn(request.bundle());
        }
        commands.entity(entity).insert(LspInitialized(
            manager.document_for(entity, &fv.path).unwrap().version,
        ));
    }
}
