use vmux_vault::{
    ConnectionProvider, Destination, Operation, SessionState, Snapshot, WorkflowState,
};

#[vmux_api::ui_state(Default, Eq, version = 5)]
pub struct VaultUiState {
    pub vault: Snapshot,
    pub operation: Option<Operation>,
    pub generated_recovery_key: String,
    pub recovery_upload_pending: bool,
    pub cloud_root: String,
    pub workflow: WorkflowState,
}

impl From<&SessionState> for VaultUiState {
    fn from(state: &SessionState) -> Self {
        Self {
            vault: state.vault.clone(),
            operation: state.operation.clone(),
            generated_recovery_key: state.generated_recovery_key.clone(),
            recovery_upload_pending: state.recovery_upload_pending,
            cloud_root: state.cloud_root.clone(),
            workflow: state.workflow.clone(),
        }
    }
}

impl From<&VaultUiState> for SessionState {
    fn from(state: &VaultUiState) -> Self {
        Self {
            vault: state.vault.clone(),
            operation: state.operation.clone(),
            generated_recovery_key: state.generated_recovery_key.clone(),
            recovery_upload_pending: state.recovery_upload_pending,
            cloud_root: state.cloud_root.clone(),
            workflow: state.workflow.clone(),
        }
    }
}

#[vmux_api::ui_event(Default, Eq)]
pub struct VaultRefreshRequest {
    #[serde(default)]
    pub load_repositories: bool,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultCreateRequest {
    pub repository: String,
    pub private: bool,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultConnectRequest {
    pub repository: String,
}

#[vmux_api::ui_event]
pub struct VaultSyncRequest;

#[vmux_api::ui_event]
pub struct VaultConnectGithubRequest;

#[vmux_api::ui_event]
pub struct VaultConnectFolderRequest;

#[vmux_api::ui_event]
pub struct VaultGenerateRecoveryKeyRequest;

#[vmux_api::ui_event]
pub struct VaultCreateRecoveryKeyRequest;

#[vmux_api::ui_event(Eq)]
pub struct VaultUnlockRecoveryKeyRequest {
    pub recovery_key: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultConnectCloudRequest {
    pub provider: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultCreateCloudFolderRequest {
    pub root: String,
    pub folder_name: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultChooseCloudFolderRequest {
    pub root: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct VaultProviderSelectRequest {
    pub provider: ConnectionProvider,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct VaultDestinationSelectRequest {
    pub destination: Destination,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultOwnerSelectRequest {
    pub owner: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultRepositoryNameRequest {
    pub name: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultRepositorySelectRequest {
    pub repository: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct VaultPrivacyRequest {
    pub private: bool,
}

#[vmux_api::ui_event]
pub struct VaultWorkflowCreateRequest;

#[vmux_api::ui_event]
pub struct VaultWorkflowConnectRequest;

#[vmux_api::ui_event(Eq)]
pub struct VaultRecoveryConfirmationRequest {
    pub value: String,
}

#[vmux_api::ui_event(Eq)]
pub struct VaultRecoveryInputRequest {
    pub value: String,
}
