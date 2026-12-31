use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{FileDiagnostic, LspServerState};
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};
use vmux_lsp::{EnvConfig, LaunchServer, ServerCompleted, lsp_types};

use crate::lsp::client::ServerClient;
use crate::lsp::registry::ServerSpec;
use crate::lsp::semantic::SemanticToken;
use crate::lsp::server_request::{ServerInputSender, ServerRequestSet};
use crate::lsp::uri::FileUri as LspFileUri;
use crate::lsp::{LintDiagnosticsSender, LspDiagnosticsSender, ServerKey};
use crate::platform::PlatformEditorPlugin;

pub(crate) use buffers::{
    CapturedBuffers, DocumentOriginCurrent, OpenDocParent, OriginCurrent, SnapshotView,
    StampCurrent,
};
pub use lines::LspFolds;
pub(crate) use lines::LspLine;
pub(crate) use queries::{
    BuffersCurrent, DocumentEntry, DocumentVersionAt, SnapshotEntry, WorkspaceView,
};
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
        app.add_plugins((
            PlatformEditorPlugin,
            WorkerTaskPlugin::<ServerStartOutcome>::default(),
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
                ServerRequestSet::Answer.after(DocumentSet),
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

#[derive(Clone)]
pub(crate) enum ReqKind {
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

impl Command for LspPendingRequest {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.spawn((
            vmux_lsp::PendingCallBundle::from(self.request),
            self.buffers.unwrap_or_default(),
            self.projection,
        ));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RequestStamp {
    pub(crate) core: vmux_lsp::Stamp,
    pub(crate) buffer: uuid::Uuid,
}

#[derive(Clone, Copy)]
pub struct LspOrigin {
    pub(crate) owner: Entity,
    pub(crate) stamp: RequestStamp,
    pub(crate) operation: Option<Entity>,
}

#[derive(Component, Default)]
pub(crate) struct BufferSnapshot(
    pub(crate) Vec<(Entity, uuid::Uuid, Option<Entity>, PathBuf, bool)>,
);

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

pub(crate) struct LspRequestInput<'a, 'w, 's> {
    pub(crate) entity: Entity,
    pub(crate) path: &'a Path,
    pub(crate) content_version: uuid::Uuid,
    pub(crate) synced: Option<&'a LspSynced>,
    pub(crate) unsent: bool,
    pub(crate) lookup: &'a vmux_lsp::Lookup<'w, 's>,
    pub(crate) method: &'static str,
    pub(crate) extra: serde_json::Value,
    pub(crate) kind: ReqKind,
    pub(crate) buffers: Option<BufferSnapshot>,
}

pub(crate) struct BuiltLspRequest(pub(crate) Option<LspPendingRequest>);

impl From<LspRequestInput<'_, '_, '_>> for BuiltLspRequest {
    fn from(input: LspRequestInput<'_, '_, '_>) -> Self {
        if input.unsent {
            return Self(None);
        }
        let Some(core) = input.lookup.document(input.entity, input.path) else {
            return Self(None);
        };
        if input.synced.is_some_and(|synced| synced.1 != core.version) {
            return Self(None);
        }
        let Some(uri) = LspFileUri::try_from(input.path).ok().map(|uri| uri.0) else {
            return Self(None);
        };
        let Some(key) = input.lookup.key(core.server) else {
            return Self(None);
        };
        let Some(server) = input.lookup.server(key) else {
            return Self(None);
        };
        if server != core.server {
            return Self(None);
        }
        let Some(client) = input.lookup.transport(server) else {
            return Self(None);
        };
        if !vmux_lsp::MethodProvided::from((&**client, input.method)).0 {
            return Self(None);
        }
        let mut params = serde_json::json!({ "textDocument": { "uri": uri } });
        if let (Some(obj), Some(ex)) = (params.as_object_mut(), input.extra.as_object()) {
            for (k, v) in ex {
                obj.insert(k.clone(), v.clone());
            }
        }
        let Some(request) = input
            .lookup
            .request(input.entity, input.path, input.method, params)
        else {
            return Self(None);
        };
        Self(Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: input.entity,
                kind: input.kind,
                stamp: RequestStamp {
                    core,
                    buffer: input.content_version,
                },
            },
            buffers: input.buffers,
        }))
    }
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
    wake: Option<Waker>,
}

#[derive(Component)]
struct ServerStartOutcome(Option<Result<ServerClient, String>>);

fn submit_server_starts(
    pending: Populated<
        (Entity, &PendingServerStart, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<ServerStartOutcome>>,
        ),
    >,
    env_config: Res<EnvConfig>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let (request, env_config) = (request.clone(), env_config.clone());
        let spawned = WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                ServerStartOutcome(Some(
                    ServerClient::try_from((
                        &request.spec,
                        request.root.as_path(),
                        request.diagnostics,
                        request.inputs,
                        request.wake,
                        &env_config,
                    ))
                    .map_err(|error| error.to_string()),
                ))
            },
        ))
        .0;
        if spawned {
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
            Option<&WorkerTaskFailed<ServerStartOutcome>>,
        ),
        Or<(
            With<ServerStartOutcome>,
            With<WorkerTaskFailed<ServerStartOutcome>>,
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
            .insert(ServerCompleted::from((start.0.clone(), transport)))
            .remove::<(
                LspServerStartTask,
                ServerStartOutcome,
                WorkerTaskFailed<ServerStartOutcome>,
            )>();
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct LspOpened;

#[derive(Component)]
struct LspInitialized(i32);

#[derive(Component)]
pub(crate) struct LspSynced(pub(crate) uuid::Uuid, pub(crate) i32);

#[derive(Message)]
pub struct LspSemantic {
    pub entity: Entity,
    pub path: PathBuf,
    pub tokens: Vec<SemanticToken>,
    pub origin: Option<LspOrigin>,
}

fn start(inputs: Single<&ServerInputSender>, mut commands: Commands) {
    let vmux_lsp::DiagnosticsChannel {
        sender: diagnostics,
        inbox: diagnostics_inbox,
    } = vmux_lsp::DiagnosticsChannel::default();
    let (lint_tx, lint_rx) = ChannelSender::unbounded();
    let (lint, lint_inbox) = (
        LintDiagnosticsSender(lint_tx),
        crate::lsp::LintDiagnosticsInbox(lint_rx.0),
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
