use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use crate::storage::{GeneratedRecoveryKey, Recovery};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_tasks::Task;

use crate::state::{
    Authorization, Destination, Operation, OperationKind, OperationState, SessionState, Snapshot,
    StatusSnapshot, WorkflowState,
};

pub use key::{LockRequest, Namespace};
pub use requests::{
    AuthorizationUrlRequested, COMMAND_IDS, ChooseCloudFolderRequest, CommandInvocation,
    ConnectCloudRequest, ConnectFolderRequest, ConnectGithubRequest, ConnectRequest,
    CreateCloudFolderRequest, CreateRecoveryKeyRequest, CreateRequest, DestinationSelectRequest,
    GenerateRecoveryKeyRequest, OwnerSelectRequest, PrivacyRequest, ProviderSelectRequest,
    RecoveryConfirmationRequest, RecoveryInputRequest, RefreshRequest, RepositoryNameRequest,
    RepositorySelectRequest, SyncRequest, UnlockRecoveryKeyRequest, WorkflowConnectRequest,
    WorkflowCreateRequest,
};
pub use undo::{DeleteFileRequest, DeletedFile, RecentTarget};

mod connect;
pub(crate) mod key;
mod operation;
pub(crate) mod process;
mod reconcile;
mod requests;
mod runtime;
mod sync;
mod undo;
mod workflow;

struct OperationPlugin;
struct RuntimePlugin;
struct WorkflowPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CommandSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct WorkflowSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct OperationSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RuntimeSet;

pub struct VaultPlugin;

impl Plugin for VaultPlugin {
    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<crate::platform::EnvConfig>()
        {
            app.insert_resource(crate::platform::EnvConfig::from(()));
        }
        app.add_plugins((
            vmux_ecs::GenerationPlugin::<Namespace>::default(),
            vmux_ecs::GenerationPlugin::<key::VaultKey>::default(),
            key::KeyAuthorityPlugin,
            sync::SyncPlugin,
            connect::ConnectionPlugin,
            RuntimePlugin,
            OperationPlugin,
            WorkflowPlugin,
            undo::VaultUndoPlugin,
        ))
        .add_systems(Update, dispatch.in_set(CommandSet));
    }
}

#[derive(Component)]
pub struct Registry {
    pub dirty: bool,
    pub loaded: bool,
    load_repositories: bool,
    pub(crate) generation: u64,
    pub revision: u64,
    pub snapshot: Snapshot,
}

#[derive(QueryData)]
struct VaultKeyNamespace {
    entity: Entity,
    generation: &'static vmux_ecs::Generation<Namespace>,
    storage: &'static key::AcceptedStorage,
}

#[derive(QueryFilter)]
struct KeyNamespaceRegistry {
    _registry: With<Registry>,
    _key_namespace: With<key::KeyNamespace>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            dirty: true,
            loaded: false,
            load_repositories: false,
            generation: 1,
            revision: 0,
            snapshot: Snapshot::default(),
        }
    }
}

#[derive(Component)]
struct VaultScanTask {
    generation: u64,
    task: Task<(Snapshot, crate::storage::Status)>,
}

#[derive(Clone, Copy)]
struct VaultOperationTag;

#[derive(Component, Default)]
#[require(SessionState, VaultWorkflow)]
pub struct Session {
    snapshot_revision: u64,
    revision: u64,
    emitted_revision: u64,
    state: SessionState,
}

#[derive(Component, Default)]
struct VaultWorkflow {
    state: WorkflowState,
}

impl From<(u64, OperationKind)> for Session {
    fn from((operation_id, kind): (u64, OperationKind)) -> Self {
        let mut subscriber = Self::default();
        subscriber.state.operation = Some(Operation::from((operation_id, kind)));
        subscriber.revision = 1;
        subscriber
    }
}

#[derive(Component)]
struct VaultOperationContext {
    operation_id: u64,
    webview: Option<Entity>,
    kind: OperationKind,
}

#[derive(Component, Default)]
struct PendingVaultOperation;

#[derive(Component, Default)]
struct ReadyVaultOperation;

#[derive(Component, Clone)]
struct VaultOperationSpec<R: Send + Sync + 'static>(R);

#[derive(Component)]
struct VaultOperationTask {
    task: Task<Result<VaultOperationOutput, String>>,
    progress: Mutex<mpsc::Receiver<Authorization>>,
    canceled: Arc<AtomicBool>,
}

pub(crate) struct VaultOperationOutput {
    message: String,
    pending_upload: bool,
    generated_recovery_key: Option<GeneratedRecoveryKey>,
}

#[derive(Component, Default)]
struct VaultAutoSync {
    requested: bool,
    initial_scan_complete: bool,
    remote_check: bool,
}

#[derive(Component, Default)]
struct VaultRecoveryState {
    service: Recovery,
    pending_key: Option<GeneratedRecoveryKey>,
}

#[derive(Component)]
pub struct StatusProjection(pub StatusSnapshot);

fn dispatch(
    mut commands: PopulatedMessageReader<CommandInvocation>,
    sessions: Query<(&Session, &VaultWorkflow)>,
    mut refresh: MessageWriter<RefreshRequest>,
    mut sync: MessageWriter<SyncRequest>,
    mut generate_recovery: MessageWriter<GenerateRecoveryKeyRequest>,
    mut destination: MessageWriter<DestinationSelectRequest>,
) {
    for invocation in commands.read() {
        let target = invocation.target;
        let Ok((session, workflow)) = sessions.get(target) else {
            continue;
        };
        let pending = session
            .state
            .operation
            .as_ref()
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)));
        match invocation.id.as_str() {
            "vault_refresh" => {
                refresh.write(RefreshRequest {
                    target,
                    load_repositories: false,
                });
            }
            "vault_sync" if workflow.state.connected && !pending => {
                sync.write(SyncRequest { target });
            }
            "vault_generate_recovery_key"
                if session.state.vault.unlocked
                    && !session.state.vault.recovery_enabled
                    && session.state.generated_recovery_key.is_empty()
                    && !pending =>
            {
                generate_recovery.write(GenerateRecoveryKeyRequest { target });
            }
            "vault_destination_create" if !workflow.state.connected => {
                destination.write(DestinationSelectRequest {
                    target,
                    destination: Destination::Create,
                });
            }
            "vault_destination_existing" if !workflow.state.connected => {
                destination.write(DestinationSelectRequest {
                    target,
                    destination: Destination::Existing,
                });
            }
            _ => {}
        }
    }
}
