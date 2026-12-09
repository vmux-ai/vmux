use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::SequenceCounter;

use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectCloudRequest, VaultConnectFolderRequest,
    VaultConnectGithubRequest, VaultConnectRequest, VaultCreateCloudFolderRequest,
    VaultCreateRecoveryKeyRequest, VaultCreateRequest, VaultGenerateRecoveryKeyRequest,
    VaultOperationKind, VaultSyncRequest, VaultUnlockRecoveryKeyRequest,
};

use super::super::{
    PendingVaultOperation, VaultOperationContext, VaultOperationRequest, VaultOperationTag,
    VaultRegistry, VaultSubscriber,
};

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(queue_create)
            .add_observer(queue_connect)
            .add_observer(queue_sync)
            .add_observer(queue_connect_github)
            .add_observer(queue_connect_folder)
            .add_observer(queue_generate_recovery_key)
            .add_observer(queue_create_recovery_key)
            .add_observer(queue_unlock_recovery_key)
            .add_observer(queue_connect_cloud)
            .add_observer(queue_create_cloud_folder)
            .add_observer(queue_choose_cloud_folder);
    }
}

#[derive(SystemParam)]
struct VaultOperationQueue<'w, 's> {
    sequences: Query<'w, 's, &'static mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    subscribers: Query<'w, 's, &'static mut VaultSubscriber>,
    commands: Commands<'w, 's>,
}

impl VaultOperationQueue<'_, '_> {
    fn next(&mut self) -> Option<u64> {
        let mut sequence = self.sequences.single_mut().ok()?;
        Some(vmux_ecs::SequenceCounterMut(&mut sequence).next())
    }

    fn begin(&mut self, target: Entity, operation_id: u64, kind: VaultOperationKind) {
        if let Ok(mut subscriber) = self.subscribers.get_mut(target) {
            super::super::SubscriberState(&mut subscriber).begin_operation(operation_id, kind);
        } else {
            self.commands
                .entity(target)
                .insert(VaultSubscriber::pending(operation_id, kind));
        }
    }
}

fn queue_create(trigger: On<UiInput<VaultCreateRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::Create);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Create,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}

fn queue_connect(trigger: On<UiInput<VaultConnectRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::Connect);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Connect,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}

fn queue_sync(trigger: On<UiInput<VaultSyncRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::Sync);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Sync,
        },
        VaultOperationRequest::new(trigger.event().payload),
    ));
}

fn queue_connect_github(
    trigger: On<UiInput<VaultConnectGithubRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::ConnectGithub);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectGithub,
        },
        VaultOperationRequest::new(trigger.event().payload),
    ));
}

fn queue_connect_folder(
    trigger: On<UiInput<VaultConnectFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::ConnectFolder);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectFolder,
        },
        VaultOperationRequest::new(trigger.event().payload),
    ));
}

fn queue_generate_recovery_key(
    trigger: On<UiInput<VaultGenerateRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(
        target,
        operation_id,
        VaultOperationKind::GenerateRecoveryKey,
    );
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::GenerateRecoveryKey,
        },
        VaultOperationRequest::new(trigger.event().payload),
    ));
}

fn queue_create_recovery_key(
    trigger: On<UiInput<VaultCreateRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::CreateRecoveryKey);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::CreateRecoveryKey,
        },
        VaultOperationRequest::new(trigger.event().payload),
    ));
}

fn queue_unlock_recovery_key(
    trigger: On<UiInput<VaultUnlockRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::UnlockRecoveryKey);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::UnlockRecoveryKey,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}

fn queue_connect_cloud(
    trigger: On<UiInput<VaultConnectCloudRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::ConnectCloud);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectCloud,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}

fn queue_create_cloud_folder(
    trigger: On<UiInput<VaultCreateCloudFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::CreateCloudFolder);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::CreateCloudFolder,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}

fn queue_choose_cloud_folder(
    trigger: On<UiInput<VaultChooseCloudFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event().webview;
    queue.begin(target, operation_id, VaultOperationKind::ChooseCloudFolder);
    queue.commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ChooseCloudFolder,
        },
        VaultOperationRequest::new(trigger.event().payload.clone()),
    ));
}
