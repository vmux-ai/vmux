use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{SequenceCounter, UiEvent};

use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectCloudRequest, VaultConnectFolderRequest,
    VaultConnectGithubRequest, VaultConnectRequest, VaultCreateCloudFolderRequest,
    VaultCreateRecoveryKeyRequest, VaultCreateRequest, VaultGenerateRecoveryKeyRequest,
    VaultOperation, VaultOperationKind, VaultSyncRequest, VaultUnlockRecoveryKeyRequest,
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
        Some({
            let c = &mut sequence;
            let value = c.next;
            c.next = c.next.saturating_add(1);
            value
        })
    }

    fn begin(&mut self, target: Entity, operation_id: u64, kind: VaultOperationKind) {
        if let Ok(mut subscriber) = self.subscribers.get_mut(target) {
            match kind {
                VaultOperationKind::GenerateRecoveryKey => {
                    subscriber.state.generated_recovery_key.clear();
                }
                VaultOperationKind::ConnectCloud => {
                    subscriber.state.cloud_root.clear();
                }
                _ => {}
            }
            subscriber.state.operation = Some(VaultOperation::pending(operation_id, kind));
            subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
        } else {
            self.commands
                .entity(target)
                .insert(VaultSubscriber::pending(operation_id, kind));
        }
    }
}

fn queue_create(trigger: On<UiEvent<VaultCreateRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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

fn queue_connect(trigger: On<UiEvent<VaultConnectRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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

fn queue_sync(trigger: On<UiEvent<VaultSyncRequest>>, mut queue: VaultOperationQueue) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultConnectGithubRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultConnectFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultGenerateRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultCreateRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultUnlockRecoveryKeyRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultConnectCloudRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultCreateCloudFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
    trigger: On<UiEvent<VaultChooseCloudFolderRequest>>,
    mut queue: VaultOperationQueue,
) {
    let Some(operation_id) = queue.next() else {
        return;
    };
    let target = trigger.event_target();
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
