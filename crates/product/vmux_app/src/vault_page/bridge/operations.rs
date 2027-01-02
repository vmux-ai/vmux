use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_vault::{
    ChooseCloudFolderRequest, ConnectCloudRequest, ConnectFolderRequest, ConnectGithubRequest,
    ConnectRequest, CreateCloudFolderRequest, CreateRecoveryKeyRequest, CreateRequest,
    GenerateRecoveryKeyRequest, SyncRequest, UnlockRecoveryKeyRequest,
};

use super::super::contract::{
    VaultChooseCloudFolderRequest, VaultConnectCloudRequest, VaultConnectFolderRequest,
    VaultConnectGithubRequest, VaultConnectRequest, VaultCreateCloudFolderRequest,
    VaultCreateRecoveryKeyRequest, VaultCreateRequest, VaultGenerateRecoveryKeyRequest,
    VaultSyncRequest, VaultUnlockRecoveryKeyRequest,
};

pub(super) struct OperationsBridgePlugin;

impl Plugin for OperationsBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<VaultCreateRequest, CreateRequest> {
                map: |target, p| CreateRequest {
                    target,
                    repository: p.repository.clone(),
                    private: p.private,
                },
            },
            UiEventMessagePlugin::<VaultConnectRequest, ConnectRequest> {
                map: |target, p| ConnectRequest {
                    target,
                    repository: p.repository.clone(),
                },
            },
            UiEventMessagePlugin::<VaultSyncRequest, SyncRequest> {
                map: |target, _| SyncRequest { target },
            },
            UiEventMessagePlugin::<VaultConnectGithubRequest, ConnectGithubRequest> {
                map: |target, _| ConnectGithubRequest { target },
            },
            UiEventMessagePlugin::<VaultConnectFolderRequest, ConnectFolderRequest> {
                map: |target, _| ConnectFolderRequest { target },
            },
            UiEventMessagePlugin::<VaultGenerateRecoveryKeyRequest, GenerateRecoveryKeyRequest> {
                map: |target, _| GenerateRecoveryKeyRequest { target },
            },
            UiEventMessagePlugin::<VaultCreateRecoveryKeyRequest, CreateRecoveryKeyRequest> {
                map: |target, _| CreateRecoveryKeyRequest { target },
            },
            UiEventMessagePlugin::<VaultUnlockRecoveryKeyRequest, UnlockRecoveryKeyRequest> {
                map: |target, p| UnlockRecoveryKeyRequest {
                    target,
                    recovery_key: p.recovery_key.clone(),
                },
            },
            UiEventMessagePlugin::<VaultConnectCloudRequest, ConnectCloudRequest> {
                map: |target, p| ConnectCloudRequest {
                    target,
                    provider: p.provider.clone(),
                },
            },
            UiEventMessagePlugin::<VaultCreateCloudFolderRequest, CreateCloudFolderRequest> {
                map: |target, p| CreateCloudFolderRequest {
                    target,
                    root: p.root.clone(),
                    folder_name: p.folder_name.clone(),
                },
            },
            UiEventMessagePlugin::<VaultChooseCloudFolderRequest, ChooseCloudFolderRequest> {
                map: |target, p| ChooseCloudFolderRequest {
                    target,
                    root: p.root.clone(),
                },
            },
        ));
    }
}
