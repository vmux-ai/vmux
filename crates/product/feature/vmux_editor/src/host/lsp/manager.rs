use crate::host::language::LspEditDirty;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::FileUiStateWrite;
use vmux_ecs::event::{FileDiagnostic, FileHover, FileHoverState, LspServerState, OutlineEvent};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};
use vmux_lsp::{
    DocumentBinding, DocumentPath, LaunchServer, LspEnvConfig, Root as WorkspaceRoot, Server,
    ServerCompleted, lsp_types,
};

use crate::host::editor::{EditReadOnly, FileView};
use crate::lsp::client::ServerClient;
use crate::lsp::registry::ServerSpec;
use crate::lsp::server_request::ServerInputSender;
use crate::lsp::{LintDiagnosticsSender, LspDiagnosticsSender, OpenDoc, ServerKey};
use crate::platform::{EditorPlatform, Host};

pub use lines::LspFolds;
pub(crate) use lines::LspLine;
#[cfg(test)]
pub(crate) use tests::DocumentFixture;
pub use vmux_lsp::RestartServer as LspRestartRequest;
pub(crate) use vmux_lsp::{
    ChangeDocument as LspDocumentChangeRequest, CloseDocument as LspDocumentCloseRequest,
};

mod buffers;
mod dispatch;
mod lifecycle;
mod lines;
mod offers;
mod queries;
mod reporting;
#[cfg(test)]
mod tests;

pub(crate) struct ManagerPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DocumentSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DocumentPhase {
    Sync,
    Status,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DiagnosticsSet;

impl Plugin for ManagerPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<LspEnvConfig>() {
            app.insert_resource(Host::read_env_config());
        }
        app.add_plugins((
            BlockingTaskPlugin::<ServerStartOutcome>::default(),
            lifecycle::ServersPlugin,
            dispatch::RequestsPlugin,
            reporting::DiagnosticsPlugin,
            offers::CodeActionsPlugin,
        ))
        .add_systems(Startup, start)
        .add_systems(Update, submit_server_starts.in_set(JobSet::Submit))
        .add_systems(
            Update,
            finish_server_starts
                .after(JobSet::Apply)
                .before(vmux_lsp::Set::Servers),
        )
        .configure_sets(
            Update,
            (
                crate::lsp::server_request::ServerRequestSet::Answer.after(DocumentSet),
                (DocumentPhase::Sync, DocumentPhase::Status)
                    .chain()
                    .in_set(DocumentSet)
                    .after(vmux_lsp::Set::Documents)
                    .before(vmux_lsp::Set::Diagnostics),
            ),
        )
        .add_message::<LspRestartRequest>()
        .add_message::<LspCodeActionRequest>();
    }
}

enum ReqKind {
    Hover { line: u32, col: u32 },
    Definition,
    References,
    Rename { root: PathBuf },
    CodeAction,
    Formatting { path: PathBuf, root: PathBuf },
    Completion { line: u32, replace_from_col: u32 },
    Folding { path: PathBuf },
    DocumentSymbol,
    SemanticTokens { key: ServerKey, path: PathBuf },
}

#[derive(Component)]
pub(crate) struct LspRequestOperation {
    target: Entity,
    kind: ReqKind,
    stamp: RequestStamp,
}

pub(crate) struct LspPendingRequest {
    projection: LspRequestOperation,
    request: vmux_lsp::PendingCall,
    buffers: Option<BufferSnapshot>,
}

impl LspPendingRequest {
    pub(crate) fn bundle(self) -> impl Bundle {
        (
            self.request.bundle(),
            self.buffers.unwrap_or_default(),
            self.projection,
        )
    }
}

#[derive(Clone, Copy)]
struct RequestStamp {
    core: vmux_lsp::Stamp,
    buffer: uuid::Uuid,
}

#[derive(Clone, Copy)]
pub struct LspOrigin {
    owner: Entity,
    stamp: RequestStamp,
    operation: Option<Entity>,
}

#[derive(Component, Default)]
struct BufferSnapshot(Vec<(Entity, uuid::Uuid, Option<Entity>, PathBuf, bool)>);

impl LspOrigin {
    pub(crate) fn server(&self) -> Entity {
        self.stamp.core.server
    }
}

pub(crate) struct GuardedResponse<E: Event> {
    pub(crate) origin: LspOrigin,
    pub(crate) event: E,
}

impl<E> Command for GuardedResponse<E>
where
    E: Event,
    for<'a> E::Trigger<'a>: Default,
{
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(Response {
            origin: self.origin,
            event: Some(self.event),
        });
    }
}

#[derive(Event)]
struct Response<E: Event> {
    origin: LspOrigin,
    event: Option<E>,
}

#[derive(Event)]
struct GuardedOffer {
    origin: LspOrigin,
    actions: Vec<lsp_types::CodeActionOrCommand>,
}

impl Command for GuardedOffer {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

#[derive(Message)]
pub struct LspGoto {
    pub entity: Entity,
    pub path: PathBuf,
    pub line: u32,
    pub utf16_col: u32,
    pub origin: Option<LspOrigin>,
}

#[derive(Message)]
pub struct LspRequestedEdit {
    pub entity: Entity,
    pub root: PathBuf,
    pub result: Result<lsp_types::WorkspaceEdit, String>,
    pub origin: Option<LspOrigin>,
}

#[derive(SystemParam)]
pub struct LspManager<'w, 's> {
    servers: Query<'w, 's, (Entity, &'static ServerKey), With<Server>>,
    documents: Query<
        'w,
        's,
        (
            Entity,
            &'static DocumentPath,
            &'static OpenDoc,
            &'static ChildOf,
        ),
    >,
    lookup: vmux_lsp::Lookup<'w, 's>,
    bindings: Query<'w, 's, &'static DocumentBinding>,
    editors: Query<'w, 's, (Entity, EditReadOnly)>,
    snapshots: Query<'w, 's, &'static BufferSnapshot>,
    synced: Query<'w, 's, &'static LspSynced>,
    views: Query<'w, 's, &'static FileView>,
    unsent: Query<'w, 's, (), With<LspEditDirty>>,
    roots: Query<'w, 's, (Entity, &'static vmux_ecs::Cwd), With<WorkspaceRoot>>,
}

#[derive(Component)]
struct LspContext {
    diagnostics: LspDiagnosticsSender,
    inputs: ServerInputSender,
}

#[derive(Component)]
struct LspServerStartTask(LaunchServer);

#[derive(Component, Clone)]
struct PendingServerStart {
    spec: ServerSpec,
    root: PathBuf,
    diagnostics: LspDiagnosticsSender,
    inputs: ServerInputSender,
    wake: Option<std::task::Waker>,
}

#[derive(Component)]
struct ServerStartOutcome(Option<Result<ServerClient, String>>);

fn submit_server_starts(
    pending: Populated<
        (Entity, &PendingServerStart, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ServerStartOutcome>>,
        ),
    >,
    env_config: Res<LspEnvConfig>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let request = request.clone();
        let env_config = env_config.clone();
        if submit.spawn(entity, Lane::Long, move || {
            ServerStartOutcome(Some(
                ServerClient::spawn_with_wake(
                    &request.spec,
                    &request.root,
                    request.diagnostics,
                    request.inputs,
                    request.wake,
                    &env_config,
                )
                .map_err(|error| error.to_string()),
            ))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingServerStart>()
                .try_insert(OperationState::Running);
        }
    }
}

fn finish_server_starts(
    mut starts: Populated<
        (
            Entity,
            &LspServerStartTask,
            Option<&mut ServerStartOutcome>,
            Option<&BlockingTaskFailed<ServerStartOutcome>>,
        ),
        Or<(
            With<ServerStartOutcome>,
            With<BlockingTaskFailed<ServerStartOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, start, outcome, failed) in &mut starts {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("startup result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let transport = value.map(vmux_lsp::Transport::from);
        commands
            .entity(entity)
            .insert(ServerCompleted::new(start.0.clone(), transport))
            .remove::<(
                LspServerStartTask,
                ServerStartOutcome,
                BlockingTaskFailed<ServerStartOutcome>,
            )>();
    }
}

impl LspManager<'_, '_> {
    pub(crate) fn semantic_tokens(&self, entity: Entity, path: &Path) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let key = key.clone();
        let client = self.client(&key)?;
        if !client.provides("textDocument/semanticTokens/full") {
            return None;
        }
        let params = serde_json::json!({ "textDocument": { "uri": uri } });
        let stamp = self.request_stamp(entity, path)?;
        let request =
            self.lookup
                .request(entity, path, "textDocument/semanticTokens/full", params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind: ReqKind::SemanticTokens {
                    key,
                    path: path.to_path_buf(),
                },
                stamp,
            },
            buffers: None,
        })
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct LspOpened;

#[derive(Component)]
struct LspInitialized(i32);

#[derive(Component)]
struct LspSynced(uuid::Uuid, i32);

#[derive(SystemParam)]
struct LspResponseWriters<'w> {
    goto: MessageWriter<'w, LspGoto>,
    folds: MessageWriter<'w, LspFolds>,
    semantic: MessageWriter<'w, LspSemantic>,
    edit: MessageWriter<'w, LspRequestedEdit>,
}

impl LspResponseWriters<'_> {
    pub(super) fn dispatch_response(
        &mut self,
        request: &LspRequestOperation,
        value: serde_json::Value,
        origin: LspOrigin,
        ready: bool,
        dark: bool,
        manager: &LspManager,
        commands: &mut Commands,
    ) {
        match &request.kind {
            ReqKind::Hover { line, col } => {
                let blocks = offers::HoverMarkdown::parse_hover(&value, dark);
                if !blocks.is_empty() && ready {
                    commands.queue(GuardedResponse {
                        origin,
                        event: FileUiStateWrite::from_event(
                            request.target,
                            &FileHoverState {
                                value: Some(FileHover {
                                    line: *line,
                                    col: *col,
                                    blocks,
                                }),
                            },
                        ),
                    });
                }
            }
            ReqKind::Definition => {
                if let Some((path, line, utf16_col)) =
                    dispatch::LspResponseDecoder(&value).parse_definition()
                {
                    self.goto.write(LspGoto {
                        entity: request.target,
                        path,
                        line,
                        utf16_col,
                        origin: Some(origin),
                    });
                }
            }
            ReqKind::Rename { root } => self.dispatch_rename(request.target, &value, root, origin),
            ReqKind::CodeAction => {
                self.dispatch_code_actions(request.target, &value, origin, ready, commands);
            }
            ReqKind::Formatting { path, root } => {
                self.dispatch_formatting(request.target, &value, path, root, origin);
            }
            ReqKind::References => {
                self.dispatch_references(request.target, &value, origin, commands);
            }
            ReqKind::Completion {
                line,
                replace_from_col,
            } => {
                let items = dispatch::LspResponseDecoder(&value).parse_completion();
                commands.queue(GuardedResponse {
                    origin,
                    event: crate::host::panel::CompletionResult::new(
                        request.target,
                        items,
                        *replace_from_col,
                        *line,
                    )
                    .with_origin(origin),
                });
            }
            ReqKind::Folding { path } => {
                let result = value.get("result").unwrap_or(&serde_json::Value::Null);
                self.folds.write(LspFolds {
                    entity: request.target,
                    path: path.clone(),
                    regions: lines::LspFoldsParser(result).regions(),
                    origin: Some(origin),
                });
            }
            ReqKind::DocumentSymbol if ready => {
                let result = value.get("result").unwrap_or(&serde_json::Value::Null);
                let items = Vec::from(crate::host::explorer::OutlineRows::from_lsp(result));
                let event = FileUiStateWrite::from_event(request.target, &OutlineEvent { items });
                commands.queue(GuardedResponse { origin, event });
            }
            ReqKind::DocumentSymbol => {}
            ReqKind::SemanticTokens { key, path } => {
                self.semantic.write(LspSemantic {
                    entity: request.target,
                    path: path.clone(),
                    tokens: dispatch::LspResponseDecoder(&value)
                        .parse_semantic_tokens(manager.semantic_legend(key).as_ref()),
                    origin: Some(origin),
                });
            }
        }
    }

    pub(super) fn dispatch_references(
        &self,
        target: Entity,
        value: &serde_json::Value,
        origin: LspOrigin,
        commands: &mut Commands,
    ) {
        let items = lines::LspReferencesParser(value).items();
        commands.queue(GuardedResponse {
            origin,
            event: crate::host::panel::ReferencesResult::new(target, items).with_origin(origin),
        });
    }
}

#[derive(Message)]
pub struct LspSemantic {
    pub entity: Entity,
    pub path: PathBuf,
    pub tokens: Vec<crate::lsp::semantic::SemanticToken>,
    pub origin: Option<LspOrigin>,
}

fn start(inputs: Single<&ServerInputSender>, mut commands: Commands) {
    let (diagnostics, diagnostics_inbox) = LspDiagnosticsSender::channel();
    let (lint_tx, lint_rx) = crossbeam_channel::unbounded();
    let (lint, lint_inbox) = (
        LintDiagnosticsSender(lint_tx),
        crate::lsp::LintDiagnosticsInbox(lint_rx),
    );
    commands.spawn((
        Name::new("LSP manager"),
        LspContext {
            diagnostics,
            inputs: inputs.clone(),
        },
    ));
    commands.spawn((Name::new("LSP diagnostics"), diagnostics_inbox));
    commands.spawn((Name::new("Lint diagnostics"), lint, lint_inbox));
}

#[derive(Component, Default)]
struct LspDiagnostics {
    mapped: Vec<FileDiagnostic>,
    source: Option<(Entity, i32, uuid::Uuid)>,
}

#[derive(Component, Default)]
struct LintDiagnostics(Vec<FileDiagnostic>);

#[derive(Component)]
pub(crate) struct OfferedCodeActions(pub(crate) Vec<lsp_types::CodeActionOrCommand>, LspOrigin);

#[derive(Component, Default)]
struct CodeActionSelection(usize);

#[derive(Component, Default)]
pub struct DiagSent(PathBuf, Vec<FileDiagnostic>);

#[derive(Message)]
pub struct LspCodeActionRequest {
    pub entity: Entity,
    pub path: PathBuf,
    pub from_line: u32,
    pub to_line: u32,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct LintRan;

#[derive(Component)]
pub struct LspStatusSent {
    state: LspServerState,
    path: PathBuf,
}
