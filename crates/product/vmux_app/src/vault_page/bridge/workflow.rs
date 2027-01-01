use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_vault::{
    DestinationSelectRequest, OwnerSelectRequest, PrivacyRequest, ProviderSelectRequest,
    RecoveryConfirmationRequest, RecoveryInputRequest, RefreshRequest, RepositoryNameRequest,
    RepositorySelectRequest, WorkflowConnectRequest, WorkflowCreateRequest,
};

use super::super::contract::{
    VaultDestinationSelectRequest, VaultOwnerSelectRequest, VaultPrivacyRequest,
    VaultProviderSelectRequest, VaultRecoveryConfirmationRequest, VaultRecoveryInputRequest,
    VaultRefreshRequest, VaultRepositoryNameRequest, VaultRepositorySelectRequest,
    VaultWorkflowConnectRequest, VaultWorkflowCreateRequest,
};

pub(super) struct WorkflowBridgePlugin;

impl Plugin for WorkflowBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<VaultRefreshRequest, RefreshRequest> {
                map: |target, p| RefreshRequest {
                    target,
                    load_repositories: p.load_repositories,
                },
            },
            UiEventMessagePlugin::<VaultProviderSelectRequest, ProviderSelectRequest> {
                map: |target, p| ProviderSelectRequest {
                    target,
                    provider: p.provider,
                },
            },
            UiEventMessagePlugin::<VaultDestinationSelectRequest, DestinationSelectRequest> {
                map: |target, p| DestinationSelectRequest {
                    target,
                    destination: p.destination,
                },
            },
            UiEventMessagePlugin::<VaultOwnerSelectRequest, OwnerSelectRequest> {
                map: |target, p| OwnerSelectRequest {
                    target,
                    owner: p.owner.clone(),
                },
            },
            UiEventMessagePlugin::<VaultRepositoryNameRequest, RepositoryNameRequest> {
                map: |target, p| RepositoryNameRequest {
                    target,
                    name: p.name.clone(),
                },
            },
            UiEventMessagePlugin::<VaultRepositorySelectRequest, RepositorySelectRequest> {
                map: |target, p| RepositorySelectRequest {
                    target,
                    repository: p.repository.clone(),
                },
            },
            UiEventMessagePlugin::<VaultPrivacyRequest, PrivacyRequest> {
                map: |target, p| PrivacyRequest {
                    target,
                    private: p.private,
                },
            },
            UiEventMessagePlugin::<VaultWorkflowCreateRequest, WorkflowCreateRequest> {
                map: |target, _| WorkflowCreateRequest { target },
            },
            UiEventMessagePlugin::<VaultWorkflowConnectRequest, WorkflowConnectRequest> {
                map: |target, _| WorkflowConnectRequest { target },
            },
            UiEventMessagePlugin::<VaultRecoveryConfirmationRequest, RecoveryConfirmationRequest> {
                map: |target, p| RecoveryConfirmationRequest {
                    target,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<VaultRecoveryInputRequest, RecoveryInputRequest> {
                map: |target, p| RecoveryInputRequest {
                    target,
                    value: p.value.clone(),
                },
            },
        ));
    }
}
