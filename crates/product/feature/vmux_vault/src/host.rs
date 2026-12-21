use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use crate::storage::{GeneratedRecoveryKey, VaultRecovery};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_ecs::{UiState, UiStatePlugin};

use crate::state::{
    VaultAuthorization, VaultCompletion, VaultOperation, VaultOperationKind, VaultOperationState,
    VaultSnapshot, VaultUiState, VaultWorkflowState,
};

mod connect;
pub(crate) mod key;
mod operation;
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
    dirty: bool,
    loaded: bool,
    load_repositories: bool,
    generation: u64,
    revision: u64,
    snapshot: VaultSnapshot,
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
        SubscriberState(&mut subscriber).begin_operation(operation_id, kind);
        subscriber
    }
}

struct SubscriberState<'a>(&'a mut VaultSubscriber);

impl SubscriberState<'_> {
    fn begin_operation(&mut self, operation_id: u64, kind: VaultOperationKind) {
        match kind {
            VaultOperationKind::GenerateRecoveryKey => {
                self.0.state.generated_recovery_key.clear();
            }
            VaultOperationKind::ConnectCloud => {
                self.0.state.cloud_root.clear();
            }
            _ => {}
        }
        self.0.state.operation = Some(VaultOperation::pending(operation_id, kind));
        self.touch();
    }

    fn authorize(&mut self, operation_id: u64, authorization: VaultAuthorization) {
        let Some(operation) = self.0.state.operation.as_mut() else {
            return;
        };
        if operation.operation_id != operation_id {
            return;
        }
        operation.state = VaultOperationState::Authorizing(authorization);
        self.touch();
    }

    fn complete_operation(
        &mut self,
        operation_id: u64,
        kind: VaultOperationKind,
        mut completion: VaultCompletion,
    ) {
        if completion.success {
            match kind {
                VaultOperationKind::Sync => {
                    self.0.state.recovery_upload_pending = false;
                }
                VaultOperationKind::GenerateRecoveryKey => {
                    self.0
                        .state
                        .generated_recovery_key
                        .clone_from(&completion.message);
                    completion.message.clear();
                }
                VaultOperationKind::CreateRecoveryKey => {
                    self.0.state.generated_recovery_key.clear();
                    self.0.state.recovery_upload_pending = completion.pending_upload;
                }
                VaultOperationKind::ConnectCloud => {
                    self.0.state.cloud_root.clone_from(&completion.message);
                }
                _ => {}
            }
        } else if kind == VaultOperationKind::CreateRecoveryKey {
            self.0.state.generated_recovery_key.clear();
        }
        let Some(operation) = self.0.state.operation.as_mut() else {
            return;
        };
        if operation.operation_id != operation_id {
            return;
        }
        operation.state = VaultOperationState::Completed(completion);
        self.touch();
    }

    fn synchronize(&mut self, revision: u64, snapshot: &VaultSnapshot) -> bool {
        if self.0.snapshot_revision == revision {
            return false;
        }
        self.0.snapshot_revision = revision;
        self.0.state.vault = snapshot.clone();
        self.touch();
        true
    }

    fn touch(&mut self) {
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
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
pub(crate) struct VaultStatusProjection(pub(crate) vmux_api::vault::VaultStatusSnapshot);

pub(crate) struct VaultRegistryState<'a>(pub(crate) &'a mut VaultRegistry);

impl VaultRegistryState<'_> {
    pub(crate) fn publish(&mut self, snapshot: VaultSnapshot) {
        self.0.snapshot = snapshot;
        self.0.dirty = false;
        self.0.loaded = true;
        self.0.revision = self.0.revision.wrapping_add(1);
    }

    pub(crate) fn invalidate(&mut self) {
        self.0.dirty = true;
        self.0.loaded = false;
        self.0.generation = self.0.generation.wrapping_add(1);
    }
}

pub(crate) struct VaultRegistryView<'a>(pub(crate) &'a VaultRegistry);

impl VaultRegistryView<'_> {
    pub(crate) fn current(&self) -> bool {
        self.0.loaded && !self.0.dirty
    }
}
