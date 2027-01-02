#[cfg(feature = "host")]
use bevy_ecs::prelude::Component;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};

#[vmux_api::contract(Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    CloudFolder,
    Github,
    Git,
}

#[vmux_api::contract(Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatusSnapshot {
    pub root: String,
    pub connected: bool,
    pub encrypted: bool,
    pub unlocked: bool,
    pub recovery_key: bool,
    pub automatic_backup: bool,
    pub provider: Option<Provider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    pub branch: String,
    pub local_changes: u32,
    pub ahead: u32,
    pub behind: u32,
    pub sync_needed: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct Snapshot {
    pub root: String,
    pub initialized: bool,
    pub encrypted: bool,
    pub unlocked: bool,
    pub vault_id: String,
    pub cipher: String,
    pub recovery_enabled: bool,
    pub remote: String,
    pub branch: String,
    pub tracked_count: u32,
    pub dirty: u32,
    pub pending_paths: Vec<String>,
    pub ahead: u32,
    pub behind: u32,
    pub sync_failed: bool,
    pub github_owner: String,
    pub github_owners: Vec<String>,
    pub repositories: Vec<Repository>,
    pub repositories_loaded: bool,
    pub error: String,
}

#[vmux_api::contract(Eq)]
pub struct Authorization {
    pub code: String,
    pub url: String,
}

#[vmux_api::contract(Eq)]
pub struct Completion {
    pub success: bool,
    pub message: String,
    pub pending_upload: bool,
}

#[vmux_api::contract(Eq)]
pub enum OperationState {
    Pending,
    Authorizing(Authorization),
    Completed(Completion),
}

#[vmux_api::contract(Eq)]
pub struct Operation {
    pub operation_id: u64,
    pub kind: OperationKind,
    pub state: OperationState,
}

impl From<(u64, OperationKind)> for Operation {
    fn from((operation_id, kind): (u64, OperationKind)) -> Self {
        Self {
            operation_id,
            kind,
            state: OperationState::Pending,
        }
    }
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct SessionState {
    pub vault: Snapshot,
    pub operation: Option<Operation>,
    pub generated_recovery_key: String,
    pub recovery_upload_pending: bool,
    pub cloud_root: String,
    pub workflow: WorkflowState,
}

#[vmux_api::contract(Eq)]
pub struct Repository {
    pub name: String,
    pub url: String,
    pub private: bool,
    pub empty: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ConnectionProvider {
    Github,
    GoogleDrive,
    Dropbox,
    OneDrive,
}

impl ConnectionProvider {
    pub const ALL: [Self; 4] = [
        Self::Github,
        Self::GoogleDrive,
        Self::Dropbox,
        Self::OneDrive,
    ];
}

impl From<ConnectionProvider> for &'static str {
    fn from(provider: ConnectionProvider) -> Self {
        match provider {
            ConnectionProvider::Github => "GitHub",
            ConnectionProvider::GoogleDrive => "Google Drive",
            ConnectionProvider::Dropbox => "Dropbox",
            ConnectionProvider::OneDrive => "OneDrive",
        }
    }
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum Destination {
    #[default]
    Create,
    Existing,
}

#[vmux_api::contract(Copy, Eq)]
pub enum OwnerKind {
    User,
    Organization,
}

#[vmux_api::contract(Eq)]
pub struct OwnerChoice {
    pub value: String,
    pub kind: OwnerKind,
}

#[vmux_api::contract(Eq)]
pub struct RepositoryChoice {
    pub value: String,
    pub name: String,
    pub empty: bool,
}

#[vmux_api::contract(Eq, Default)]
pub enum SyncStatus {
    Failed,
    Changes(u32),
    #[default]
    Clean,
}

#[vmux_api::contract(Eq)]
pub struct Notice {
    pub success: bool,
    pub message: String,
    pub message_id: String,
}

#[vmux_api::contract(Eq)]
pub struct WorkflowState {
    pub provider: Option<ConnectionProvider>,
    pub destination: Destination,
    pub repository_name: String,
    pub selected_owner: String,
    pub selected_repository: String,
    pub private: bool,
    pub owners: Vec<OwnerChoice>,
    pub repositories: Vec<RepositoryChoice>,
    pub connected: bool,
    pub authenticated: bool,
    pub connecting: bool,
    pub pending: Option<OperationKind>,
    pub sync_status: SyncStatus,
    pub notice: Option<Notice>,
    pub github_device_code: String,
    pub recovery_confirmation: String,
    pub recovery_confirmation_complete: bool,
    pub recovery_confirmation_matches: bool,
    pub recovery_input: String,
    pub recovery_input_complete: bool,
}

impl Default for WorkflowState {
    fn default() -> Self {
        Self {
            provider: None,
            destination: Destination::Create,
            repository_name: "vmux-vault".to_string(),
            selected_owner: String::new(),
            selected_repository: String::new(),
            private: true,
            owners: Vec::new(),
            repositories: Vec::new(),
            connected: false,
            authenticated: false,
            connecting: false,
            pending: None,
            sync_status: SyncStatus::Clean,
            notice: None,
            github_device_code: String::new(),
            recovery_confirmation: String::new(),
            recovery_confirmation_complete: false,
            recovery_confirmation_matches: false,
            recovery_input: String::new(),
            recovery_input_complete: false,
        }
    }
}

#[vmux_api::contract(Copy, Eq)]
pub enum OperationKind {
    Create,
    Connect,
    Sync,
    ConnectGithub,
    ConnectFolder,
    GenerateRecoveryKey,
    CreateRecoveryKey,
    UnlockRecoveryKey,
    ConnectCloud,
    CreateCloudFolder,
    ChooseCloudFolder,
}
