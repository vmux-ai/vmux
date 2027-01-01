use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Dirty, JobWake, KeyboardOwner, OperationState};
use vmux_job::JobSet;
use vmux_lsp::registry::WorkspaceRoot as ResolvedWorkspaceRoot;
use vmux_lsp::{
    DiagnosticPath, DiagnosticsSender as LspDiagnosticsSender, DocumentApplied, DocumentBinding,
    DocumentPath, LaunchServer, Lookup, OpenDocument, Root as WorkspaceRoot, Server, ServerBinding,
    ServerFailure, Set as LspSet, StartServer, Stopped,
};
use vmux_path::PathIdentity;
use vmux_profile::Paths;

use super::buffers::ServerOverrides;
use super::{
    BuiltLspRequest, DocumentPhase, DocumentSet, LspContext, LspDiagnostics,
    LspDocumentChangeRequest, LspInitialized, LspOpened, LspRequestInput, LspServerStartTask,
    LspSynced, PendingServerStart, ReqKind,
};
use crate::EditorSettings;
use crate::host::editor::{EditReadOnly, FileView};
use crate::host::highlight::Highlighter;
use crate::host::language::LspChangeElapsed;
use crate::lsp::registry::{Registry, ResolvedServer, ServerSpec};
use crate::lsp::server_request::ServerInputSender;
use crate::lsp::{OpenDoc, ServerKey, store};
use crate::rope::ByteLen;

pub(super) struct ServersPlugin;

impl Plugin for ServersPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(Update, LspSet::Servers.after(JobSet::Apply))
            .add_systems(
                Update,
                launch_servers.after(LspSet::Servers).before(DocumentSet),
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
                    .after(LspSet::Servers)
                    .before(LspSet::Documents)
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

fn launch_servers(
    mut launches: PopulatedMessageReader<LaunchServer>,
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
        let spec = ServerSpec {
            command: key.command.clone(),
            args: key.arguments.clone(),
            ..Default::default()
        };
        commands.entity(launch.operation).insert((
            LspServerStartTask(launch.clone()),
            PendingServerStart {
                spec,
                root: key.root.clone(),
                diagnostics: LspDiagnosticsSender {
                    server: Some(launch.server),
                    ..context.diagnostics.clone()
                },
                inputs: ServerInputSender {
                    server: Some(launch.server),
                    ..context.inputs.clone()
                },
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            },
        ));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn refresh_bindings(
    views: Populated<(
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

fn prepare_servers(
    q: Populated<(Entity, &FileView, EditReadOnly), Without<LspOpened>>,
    unavailable: Query<(&ServerKey, Has<Stopped>), Or<(With<ServerFailure>, With<Stopped>)>>,
    registry: Single<&Registry>,
    If(settings): If<Single<&EditorSettings>>,
    lookup: Lookup,
    roots: Query<(Entity, &Cwd), With<WorkspaceRoot>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let overrides = BTreeMap::from(ServerOverrides(*settings));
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
        let Some(mut spec) = ResolvedServer::from((*registry, extension, &overrides)).0 else {
            commands.entity(entity).insert(LspOpened);
            continue;
        };
        let store = store::PackageStore::from(Paths::from(()).data.join("lsp"));
        match store::Resolution::from((&store, spec.command.as_str())) {
            store::Resolution::Managed(path) => spec.command = path.to_string_lossy().into_owned(),
            store::Resolution::OnPath => {}
            store::Resolution::Missing => {
                commands.entity(entity).insert(LspOpened);
                continue;
            }
        }
        let root = ResolvedWorkspaceRoot::from((&spec, view.path.parent().unwrap_or(&view.path))).0;
        let key = ServerKey {
            root: root.clone(),
            command: spec.command.clone(),
            arguments: spec.args.clone(),
        };
        commands
            .entity(entity)
            .insert(DocumentLanguage(spec.language_id));
        let existing = lookup.server(&key);
        if let Some(server) = existing {
            commands.entity(entity).insert(ServerBinding(server));
        }
        if unavailable
            .iter()
            .any(|(candidate, stopped)| !stopped && candidate == &key)
        {
            commands.entity(entity).insert(LspOpened);
            continue;
        }
        if unavailable
            .iter()
            .any(|(candidate, stopped)| stopped && candidate == &key)
        {
            continue;
        }
        if existing.is_some() {
            continue;
        }
        if let Some((_, server)) = pending_servers
            .iter()
            .find(|(candidate, _)| *candidate == key)
        {
            commands.entity(entity).insert(ServerBinding(*server));
        } else {
            let owner = roots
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
                            Cwd(root.clone()),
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
            commands.entity(entity).insert(ServerBinding(server));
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
    views: Populated<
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
    unavailable: Query<(&ServerKey, Has<Stopped>), Or<(With<ServerFailure>, With<Stopped>)>>,
    lookup: Lookup,
    mut commands: Commands,
) {
    for (entity, view, editor, binding, language) in &views {
        let Ok(key) = servers.get(binding.0) else {
            continue;
        };
        if unavailable.iter().any(|(candidate, _)| candidate == key) {
            continue;
        }
        let client_ready = lookup
            .server(key)
            .and_then(|server| lookup.transport(server))
            .is_some();
        if !client_ready || editor.core.buffer.path != view.path {
            continue;
        }
        if ByteLen::from(&editor.core.buffer.rope).0 as u64 > Highlighter::MAX_HIGHLIGHT_BYTES {
            commands.entity(entity).insert(LspOpened);
            continue;
        }
        commands.entity(entity).insert(OpenDocument {
            server: binding.0,
            path: view.path.clone(),
            language: language.0.clone(),
            text: editor.core.buffer.rope.to_string(),
            revision: Some(editor.core.revision.content),
        });
    }
}

fn acknowledge_documents(
    views: Populated<(Entity, &FileView, EditReadOnly, &DocumentApplied)>,
    lookup: Lookup,
    mut commands: Commands,
) {
    for (owner, view, editor, applied) in &views {
        if applied.revision == Some(editor.core.revision.content)
            && lookup.document(owner, &view.path).is_some_and(|stamp| {
                stamp.document == applied.document && stamp.version == applied.version
            })
        {
            let path = PathBuf::from(PathIdentity::from(&view.path));
            if path == view.path {
                commands.entity(applied.document).remove::<DiagnosticPath>();
            } else {
                commands
                    .entity(applied.document)
                    .insert(DiagnosticPath(path));
            }
            commands.entity(owner).insert((
                LspOpened,
                LspSynced(editor.core.revision.content, applied.version),
            ));
        }
        commands.entity(owner).remove::<DocumentApplied>();
    }
}

fn refresh_metadata(
    views: Populated<(Entity, &DocumentBinding, &LspInitialized)>,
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

fn sync_ready_buffers(
    views: Populated<
        (Entity, &FileView, EditReadOnly, &LspSynced),
        (With<DocumentBinding>, Without<Dirty<LspChangeElapsed>>),
    >,
    focused: Query<(), With<KeyboardOwner>>,
    lookup: Lookup,
    mut requests: MessageWriter<LspDocumentChangeRequest>,
) {
    for (owner, view, editor, synced) in &views {
        let current = lookup.document(owner, &view.path);
        let refocused =
            focused.contains(owner) && current.is_some_and(|stamp| stamp.version != synced.1);
        if (synced.0 == editor.core.revision.content && !refocused)
            || editor.core.buffer.path != view.path
        {
            continue;
        }
        requests.write(LspDocumentChangeRequest {
            owner,
            path: view.path.clone(),
            text: editor.core.buffer.rope.to_string(),
            revision: Some(editor.core.revision.content),
        });
    }
}

fn initialize_views(
    views: Populated<
        (Entity, &FileView, EditReadOnly, &LspSynced),
        (
            With<DocumentBinding>,
            Without<LspInitialized>,
            Without<Dirty<LspChangeElapsed>>,
        ),
    >,
    lookup: Lookup,
    mut commands: Commands,
) {
    for (entity, fv, editor, synced) in &views {
        let content_version = editor.core.revision.content;
        let Some(core) = lookup.document(entity, &fv.path) else {
            continue;
        };
        if synced.0 != content_version || synced.1 != core.version {
            continue;
        }
        if let Some(request) = BuiltLspRequest::from(LspRequestInput {
            entity,
            path: &fv.path,
            content_version,
            synced: Some(synced),
            unsent: false,
            lookup: &lookup,
            method: "textDocument/foldingRange",
            extra: serde_json::json!({}),
            kind: ReqKind::Folding {
                path: fv.path.clone(),
            },
            buffers: None,
        })
        .0
        {
            commands.queue(request);
        }
        if let Some(key) = lookup.key(core.server).cloned()
            && let Some(request) = BuiltLspRequest::from(LspRequestInput {
                entity,
                path: &fv.path,
                content_version,
                synced: Some(synced),
                unsent: false,
                lookup: &lookup,
                method: "textDocument/semanticTokens/full",
                extra: serde_json::json!({}),
                kind: ReqKind::SemanticTokens {
                    key,
                    path: fv.path.clone(),
                },
                buffers: None,
            })
            .0
        {
            commands.queue(request);
        }
        if vmux_markdown::Parser::try_from(&fv.path).is_err()
            && let Some(request) = BuiltLspRequest::from(LspRequestInput {
                entity,
                path: &fv.path,
                content_version,
                synced: Some(synced),
                unsent: false,
                lookup: &lookup,
                method: "textDocument/documentSymbol",
                extra: serde_json::json!({}),
                kind: ReqKind::DocumentSymbol,
                buffers: None,
            })
            .0
        {
            commands.queue(request);
        }
        commands.entity(entity).insert(LspInitialized(core.version));
    }
}
