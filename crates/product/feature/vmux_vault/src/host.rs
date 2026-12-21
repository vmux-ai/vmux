use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use crate::storage::{GeneratedRecoveryKey, VaultRecovery};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_ecs::{UiState, UiStatePlugin};

use crate::state::{
    VaultAuthorization, VaultOperation, VaultOperationKind, VaultSnapshot, VaultUiState,
    VaultWorkflowState,
};

mod connect;
pub(crate) mod key;
mod operation;
pub(crate) mod process;
mod reconcile;
mod runtime;
mod sync;
mod workflow;

struct OperationPlugin;
struct RuntimePlugin;
struct WorkflowPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct OperationSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RuntimeSet;

#[vmux_page::page]
pub struct VaultPlugin;

impl Plugin for VaultPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
        app.add_plugins(crate::ui::VaultPage::plugin()).add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .hosted(vmux_ecs::page::HostedPage::page(
                    Self::url(),
                    crate::ui::VaultPage::page().title,
                )),
        );

        app.add_plugins((
            vmux_ecs::GenerationPlugin::<key::VaultNamespace>::default(),
            vmux_ecs::GenerationPlugin::<key::VaultKey>::default(),
            crate::agent::VaultAgentPlugin,
            UiStatePlugin::<VaultUiState>::default(),
            key::KeyAuthorityPlugin,
            sync::SyncPlugin,
            connect::ConnectionPlugin,
            RuntimePlugin,
            OperationPlugin,
            WorkflowPlugin,
        ));
    }
}

#[derive(Component)]
pub(crate) struct VaultRegistry {
    pub(crate) dirty: bool,
    pub(crate) loaded: bool,
    load_repositories: bool,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    pub(crate) snapshot: VaultSnapshot,
}

impl Default for VaultRegistry {
    fn default() -> Self {
        Self {
            dirty: true,
            loaded: false,
            load_repositories: false,
            generation: 1,
            revision: 0,
            snapshot: VaultSnapshot::default(),
        }
    }
}

#[derive(Component)]
struct VaultScanTask {
    generation: u64,
    task: Task<(VaultSnapshot, crate::storage::VaultStatus)>,
}

#[derive(Clone, Copy)]
struct VaultOperationTag;

#[derive(Component, Default)]
#[require(UiState<VaultUiState>, VaultWorkflow)]
struct VaultSubscriber {
    snapshot_revision: u64,
    revision: u64,
    emitted_revision: u64,
    state: VaultUiState,
}

#[derive(Component, Default)]
struct VaultWorkflow {
    state: VaultWorkflowState,
}

impl VaultSubscriber {
    fn pending(operation_id: u64, kind: VaultOperationKind) -> Self {
        let mut subscriber = Self::default();
        subscriber.state.operation = Some(VaultOperation::pending(operation_id, kind));
        subscriber.revision = 1;
        subscriber
    }
}

#[derive(Component)]
struct VaultOperationContext {
    operation_id: u64,
    webview: Option<Entity>,
    kind: VaultOperationKind,
}

#[derive(Component, Default)]
struct PendingVaultOperation;

#[derive(Component, Default)]
struct ReadyVaultOperation;

#[derive(Component, Clone)]
struct VaultOperationRequest<R: Send + Sync + 'static>(R);

impl<R: Send + Sync + 'static> VaultOperationRequest<R> {
    fn new(request: R) -> Self {
        Self(request)
    }
}

#[derive(Component)]
struct VaultOperationTask {
    task: Task<Result<VaultOperationOutput, String>>,
    progress: Mutex<mpsc::Receiver<VaultAuthorization>>,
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

#[derive(Component)]
struct VaultRecoveryState {
    service: VaultRecovery,
    pending_key: Option<GeneratedRecoveryKey>,
}

impl Default for VaultRecoveryState {
    fn default() -> Self {
        Self {
            service: VaultRecovery::current(),
            pending_key: None,
        }
    }
}

#[derive(Component)]
pub(crate) struct VaultStatusProjection(pub(crate) crate::state::VaultStatusSnapshot);
