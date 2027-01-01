use bevy_ecs::prelude::*;

use crate::state::{ConnectionProvider, Destination};

pub const COMMAND_IDS: &[&str] = &[
    "vault_refresh",
    "vault_sync",
    "vault_generate_recovery_key",
    "vault_destination_create",
    "vault_destination_existing",
];

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CommandInvocation {
    pub target: Entity,
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AuthorizationUrlRequested {
    pub target: Entity,
    pub url: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshRequest {
    pub target: Entity,
    pub load_repositories: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CreateRequest {
    pub target: Entity,
    pub repository: String,
    pub private: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ConnectRequest {
    pub target: Entity,
    pub repository: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectGithubRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectFolderRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerateRecoveryKeyRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateRecoveryKeyRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct UnlockRecoveryKeyRequest {
    pub target: Entity,
    pub recovery_key: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ConnectCloudRequest {
    pub target: Entity,
    pub provider: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CreateCloudFolderRequest {
    pub target: Entity,
    pub root: String,
    pub folder_name: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ChooseCloudFolderRequest {
    pub target: Entity,
    pub root: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderSelectRequest {
    pub target: Entity,
    pub provider: ConnectionProvider,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DestinationSelectRequest {
    pub target: Entity,
    pub destination: Destination,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OwnerSelectRequest {
    pub target: Entity,
    pub owner: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RepositoryNameRequest {
    pub target: Entity,
    pub name: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RepositorySelectRequest {
    pub target: Entity,
    pub repository: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivacyRequest {
    pub target: Entity,
    pub private: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkflowCreateRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkflowConnectRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecoveryConfirmationRequest {
    pub target: Entity,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecoveryInputRequest {
    pub target: Entity,
    pub value: String,
}
