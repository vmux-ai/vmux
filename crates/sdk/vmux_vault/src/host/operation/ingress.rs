use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::SequenceCounter;

use crate::state::{Operation, OperationKind};

use super::super::requests::{
    ChooseCloudFolderRequest, ConnectCloudRequest, ConnectFolderRequest, ConnectGithubRequest,
    ConnectRequest, CreateCloudFolderRequest, CreateRecoveryKeyRequest, CreateRequest,
    GenerateRecoveryKeyRequest, SyncRequest, UnlockRecoveryKeyRequest,
};
use super::super::{
    PendingVaultOperation, Registry, Session, VaultOperationContext, VaultOperationSpec,
    VaultOperationTag,
};
use super::OperationPhase;

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(begin_session)
            .add_systems(
                Update,
                (
                    queue_create,
                    queue_connect,
                    queue_sync,
                    queue_connect_github,
                    queue_connect_folder,
                    queue_generate_recovery_key,
                )
                    .in_set(OperationPhase::Ingress),
            )
            .add_systems(
                Update,
                (
                    queue_create_recovery_key,
                    queue_unlock_recovery_key,
                    queue_connect_cloud,
                    queue_create_cloud_folder,
                    queue_choose_cloud_folder,
                )
                    .in_set(OperationPhase::Ingress),
            );
    }
}

#[derive(EntityEvent)]
struct VaultOperationQueued {
    #[event_target]
    target: Entity,
    operation_id: u64,
    kind: OperationKind,
}

fn begin_session(
    trigger: On<VaultOperationQueued>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(mut subscriber) = sessions.get_mut(event.target) {
        match event.kind {
            OperationKind::GenerateRecoveryKey => {
                subscriber.state.generated_recovery_key.clear();
            }
            OperationKind::ConnectCloud => {
                subscriber.state.cloud_root.clear();
            }
            _ => {}
        }
        subscriber.state.operation = Some(Operation::from((event.operation_id, event.kind)));
        subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
    } else {
        commands
            .entity(event.target)
            .insert(Session::from((event.operation_id, event.kind)));
    }
}

fn queue_create(
    mut requests: PopulatedMessageReader<CreateRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::Create,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::Create,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}

fn queue_connect(
    mut requests: PopulatedMessageReader<ConnectRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::Connect,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::Connect,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}

fn queue_sync(
    mut requests: PopulatedMessageReader<SyncRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::Sync,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::Sync,
            },
            VaultOperationSpec(*request),
        ));
    }
}

fn queue_connect_github(
    mut requests: PopulatedMessageReader<ConnectGithubRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::ConnectGithub,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::ConnectGithub,
            },
            VaultOperationSpec(*request),
        ));
    }
}

fn queue_connect_folder(
    mut requests: PopulatedMessageReader<ConnectFolderRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::ConnectFolder,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::ConnectFolder,
            },
            VaultOperationSpec(*request),
        ));
    }
}

fn queue_generate_recovery_key(
    mut requests: PopulatedMessageReader<GenerateRecoveryKeyRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::GenerateRecoveryKey,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::GenerateRecoveryKey,
            },
            VaultOperationSpec(*request),
        ));
    }
}

fn queue_create_recovery_key(
    mut requests: PopulatedMessageReader<CreateRecoveryKeyRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::CreateRecoveryKey,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::CreateRecoveryKey,
            },
            VaultOperationSpec(*request),
        ));
    }
}

fn queue_unlock_recovery_key(
    mut requests: PopulatedMessageReader<UnlockRecoveryKeyRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::UnlockRecoveryKey,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::UnlockRecoveryKey,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}

fn queue_connect_cloud(
    mut requests: PopulatedMessageReader<ConnectCloudRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::ConnectCloud,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::ConnectCloud,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}

fn queue_create_cloud_folder(
    mut requests: PopulatedMessageReader<CreateCloudFolderRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::CreateCloudFolder,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::CreateCloudFolder,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}

fn queue_choose_cloud_folder(
    mut requests: PopulatedMessageReader<ChooseCloudFolderRequest>,
    mut sequences: Query<&mut SequenceCounter<VaultOperationTag>, With<Registry>>,
    mut commands: Commands,
) {
    let Ok(mut sequence) = sequences.single_mut() else {
        return;
    };
    for request in requests.read() {
        let operation_id = sequence.next;
        sequence.next = sequence.next.saturating_add(1);
        commands.trigger(VaultOperationQueued {
            target: request.target,
            operation_id,
            kind: OperationKind::ChooseCloudFolder,
        });
        commands.spawn((
            PendingVaultOperation,
            VaultOperationContext {
                operation_id,
                webview: Some(request.target),
                kind: OperationKind::ChooseCloudFolder,
            },
            VaultOperationSpec(request.clone()),
        ));
    }
}
