use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{SequenceCounter, UiEvent};

use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectCloudRequest, VaultConnectFolderRequest,
    VaultConnectGithubRequest, VaultConnectRequest, VaultCreateCloudFolderRequest,
    VaultCreateRecoveryKeyRequest, VaultCreateRequest, VaultGenerateRecoveryKeyRequest,
    VaultOperation, VaultOperationKind, VaultSyncRequest, VaultUnlockRecoveryKeyRequest,
};

use super::super::{
    PendingVaultOperation, VaultOperationContext, VaultOperationSpec, VaultOperationTag,
    VaultRegistry, VaultSubscriber,
};

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(begin_subscriber)
            .add_observer(queue_create)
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

#[derive(EntityEvent)]
struct VaultOperationQueued {
    #[event_target]
    target: Entity,
    operation_id: u64,
    kind: VaultOperationKind,
}

fn begin_subscriber(
    trigger: On<VaultOperationQueued>,
    mut subscribers: Query<&mut VaultSubscriber>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(mut subscriber) = subscribers.get_mut(event.target) {
        match event.kind {
            VaultOperationKind::GenerateRecoveryKey => {
                subscriber.state.generated_recovery_key.clear();
            }
            VaultOperationKind::ConnectCloud => {
                subscriber.state.cloud_root.clear();
            }
            _ => {}
        }
        subscriber.state.operation = Some(VaultOperation::pending(event.operation_id, event.kind));
        subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
    } else {
        commands
            .entity(event.target)
            .insert(VaultSubscriber::pending(event.operation_id, event.kind));
    }
}

fn queue_create(
    trigger: On<UiEvent<VaultCreateRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::Create,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Create,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}

fn queue_connect(
    trigger: On<UiEvent<VaultConnectRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::Connect,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Connect,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}

fn queue_sync(
    trigger: On<UiEvent<VaultSyncRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::Sync,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::Sync,
        },
        VaultOperationSpec::new(trigger.event().payload),
    ));
}

fn queue_connect_github(
    trigger: On<UiEvent<VaultConnectGithubRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::ConnectGithub,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectGithub,
        },
        VaultOperationSpec::new(trigger.event().payload),
    ));
}

fn queue_connect_folder(
    trigger: On<UiEvent<VaultConnectFolderRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::ConnectFolder,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectFolder,
        },
        VaultOperationSpec::new(trigger.event().payload),
    ));
}

fn queue_generate_recovery_key(
    trigger: On<UiEvent<VaultGenerateRecoveryKeyRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::GenerateRecoveryKey,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::GenerateRecoveryKey,
        },
        VaultOperationSpec::new(trigger.event().payload),
    ));
}

fn queue_create_recovery_key(
    trigger: On<UiEvent<VaultCreateRecoveryKeyRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::CreateRecoveryKey,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::CreateRecoveryKey,
        },
        VaultOperationSpec::new(trigger.event().payload),
    ));
}

fn queue_unlock_recovery_key(
    trigger: On<UiEvent<VaultUnlockRecoveryKeyRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::UnlockRecoveryKey,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::UnlockRecoveryKey,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}

fn queue_connect_cloud(
    trigger: On<UiEvent<VaultConnectCloudRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::ConnectCloud,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ConnectCloud,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}

fn queue_create_cloud_folder(
    trigger: On<UiEvent<VaultCreateCloudFolderRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::CreateCloudFolder,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::CreateCloudFolder,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}

fn queue_choose_cloud_folder(
    trigger: On<UiEvent<VaultChooseCloudFolderRequest>>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<VaultRegistry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    let operation_id = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let target = trigger.event_target();
    commands.trigger(VaultOperationQueued {
        target,
        operation_id,
        kind: VaultOperationKind::ChooseCloudFolder,
    });
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id,
            webview: Some(target),
            kind: VaultOperationKind::ChooseCloudFolder,
        },
        VaultOperationSpec::new(trigger.event().payload.clone()),
    ));
}
