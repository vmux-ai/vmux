use std::sync::atomic::Ordering;

use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use bevy_cef::prelude::UiEventPlugin;
use vmux_ecs::{Generation, JobWake, OperationTarget, OperationTargetRevision};

use crate::driver::vault::{ActiveVaultOperation, VaultOperationOutcome};
use crate::state::{
    VaultChooseCloudFolderRequest, VaultCompletion, VaultConnectCloudRequest,
    VaultConnectFolderRequest, VaultConnectGithubRequest, VaultConnectRequest,
    VaultCreateCloudFolderRequest, VaultCreateRecoveryKeyRequest, VaultCreateRequest,
    VaultGenerateRecoveryKeyRequest, VaultSyncRequest, VaultUnlockRecoveryKeyRequest,
};

use super::key::{KeyCanceled, VaultNamespace};
use super::{
    OperationPlugin, OperationSet, PendingVaultOperation, ReadyVaultOperation, RuntimeSet,
    VaultOperationContext, VaultOperationOutput, VaultOperationRequest, VaultOperationTask,
    VaultRecoveryState, VaultRegistry, VaultScanTask, VaultSubscriber,
};

mod dispatch;
mod ingress;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OperationPhase {
    Prepare,
    Dispatch,
    Complete,
}

impl Plugin for OperationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventPlugin::<(
                VaultCreateRequest,
                VaultConnectRequest,
                VaultSyncRequest,
                VaultConnectGithubRequest,
                VaultConnectFolderRequest,
                VaultGenerateRecoveryKeyRequest,
                VaultCreateRecoveryKeyRequest,
                VaultUnlockRecoveryKeyRequest,
                VaultConnectCloudRequest,
                VaultCreateCloudFolderRequest,
                VaultChooseCloudFolderRequest,
            )>::default(),
            ingress::IngressPlugin,
            dispatch::DispatchPlugin,
        ))
        .configure_sets(
            Update,
            (
                OperationPhase::Prepare,
                OperationPhase::Dispatch,
                OperationPhase::Complete,
            )
                .chain()
                .after(RuntimeSet)
                .in_set(OperationSet),
        )
        .add_systems(
            Update,
            (cancel_superseded, start)
                .chain()
                .in_set(OperationPhase::Prepare),
        )
        .add_systems(
            Update,
            (drain, drain_outcomes)
                .chain()
                .in_set(OperationPhase::Complete),
        );
    }
}

impl VaultOperationOutput {
    pub(super) fn message(message: String) -> Self {
        Self {
            message,
            pending_upload: false,
            generated_recovery_key: None,
        }
    }
}

fn cancel_superseded(
    incoming: Query<
        (
            Entity,
            &VaultOperationContext,
            Has<VaultOperationRequest<VaultConnectGithubRequest>>,
        ),
        Added<PendingVaultOperation>,
    >,
    pending: Query<
        (
            Entity,
            &VaultOperationContext,
            Has<VaultOperationRequest<VaultConnectGithubRequest>>,
        ),
        With<PendingVaultOperation>,
    >,
    active: Query<
        (Entity, Option<&VaultOperationTask>),
        (
            With<VaultOperationRequest<VaultConnectGithubRequest>>,
            Without<PendingVaultOperation>,
        ),
    >,
    mut commands: Commands,
) {
    let mut latest = None;
    for (entity, context, github) in &incoming {
        if context.webview.is_none() {
            continue;
        }
        if latest.is_none_or(|(_, id, _)| context.operation_id > id) {
            latest = Some((entity, context.operation_id, github));
        }
    }
    let Some((latest, _, github)) = latest else {
        return;
    };
    let connecting = !active.is_empty();
    for (entity, task) in &active {
        if let Some(task) = task {
            task.canceled.store(true, Ordering::Release);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (entity, context, queued_github) in &pending {
        if context.webview.is_none() {
            continue;
        }
        if entity != latest && (connecting || (github && queued_github)) {
            commands.entity(entity).despawn();
        }
    }
}

fn start(
    pending: Query<(Entity, &VaultOperationContext), With<PendingVaultOperation>>,
    tasks: Query<(), With<VaultOperationTask>>,
    active: Query<(), With<ActiveVaultOperation>>,
    ready: Query<(), With<ReadyVaultOperation>>,
    scans: Query<(), With<VaultScanTask>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    if !tasks.is_empty() || !active.is_empty() || !ready.is_empty() || !scans.is_empty() {
        return;
    }
    let mut next = None;
    for (entity, operation) in &pending {
        match next {
            Some((_, operation_id)) if operation_id <= operation.operation_id => {}
            _ => next = Some((entity, operation.operation_id)),
        }
    }
    let Some((entity, _)) = next else {
        return;
    };
    commands
        .entity(entity)
        .remove::<PendingVaultOperation>()
        .insert(ReadyVaultOperation);
    JobWake::wake_if(wake.as_deref());
}

fn drain(
    mut operations: Query<(
        Entity,
        &VaultOperationContext,
        &OperationTarget,
        &OperationTargetRevision,
        &mut VaultOperationTask,
        Has<VaultOperationRequest<VaultSyncRequest>>,
        Has<VaultOperationRequest<VaultConnectGithubRequest>>,
    )>,
    mut registry: Query<(
        &mut VaultRegistry,
        &mut VaultRecoveryState,
        &Generation<VaultNamespace>,
    )>,
    mut subscribers: Query<&mut VaultSubscriber>,
    mut stack_requests: MessageWriter<vmux_layout::stack::OpenRequest>,
    mut commands: Commands,
) {
    for (entity, context, target, accepted, mut task, is_sync, is_github) in &mut operations {
        let valid = registry
            .get(target.entity())
            .is_ok_and(|(_, _, g)| g.value() == accepted.0)
            && !task.canceled.load(Ordering::Acquire);
        let webview = context.webview;
        while let Ok(progress) = task.progress.get_mut().try_recv() {
            if valid
                && let Some(webview) = webview
                && let Ok(mut subscriber) = subscribers.get_mut(webview)
                && subscriber
                    .state
                    .operation
                    .as_ref()
                    .is_some_and(|o| o.operation_id == context.operation_id)
            {
                stack_requests.write(vmux_layout::stack::OpenRequest {
                    url: Some(progress.url.clone()),
                    policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
                });
                super::SubscriberState(&mut subscriber).authorize(context.operation_id, progress);
            }
        }
        let Some(result) = future::block_on(future::poll_once(&mut task.task)) else {
            continue;
        };
        commands.entity(entity).despawn();
        if !valid {
            continue;
        }
        let Ok((mut state, mut recovery, generation)) = registry.get_mut(target.entity()) else {
            continue;
        };
        if generation.value() != accepted.0 {
            continue;
        }
        let (success, message, pending_upload, generated_recovery_key) = match result {
            Ok(output) => (
                true,
                output.message,
                output.pending_upload,
                output.generated_recovery_key,
            ),
            Err(message) => (false, message, false, None),
        };
        if let Some(key) = generated_recovery_key {
            recovery.pending_key = Some(key);
        }
        let completion = VaultCompletion {
            success,
            message,
            pending_upload,
        };
        if is_sync {
            state.snapshot.sync_failed = !success;
            state.revision = state.revision.wrapping_add(1);
        }
        if let Some(webview) = webview
            && let Ok(mut subscriber) = subscribers.get_mut(webview)
        {
            super::SubscriberState(&mut subscriber).complete_operation(
                context.operation_id,
                context.kind,
                completion,
            );
        }
        state.dirty = true;
        state.loaded = false;
        state.load_repositories |= is_github;
        state.generation = state.generation.wrapping_add(1);
    }
}

fn drain_outcomes(
    operations: Query<(
        Entity,
        &VaultOperationContext,
        &OperationTarget,
        &OperationTargetRevision,
        &VaultOperationOutcome,
        Option<&KeyCanceled>,
        Has<VaultOperationRequest<VaultSyncRequest>>,
    )>,
    mut registry: Query<(&mut VaultRegistry, &Generation<VaultNamespace>)>,
    mut subscribers: Query<&mut VaultSubscriber>,
    mut commands: Commands,
) {
    for (entity, context, target, accepted, outcome, canceled, is_sync) in &operations {
        commands.entity(entity).despawn();
        if canceled.is_some_and(|flag| flag.0.load(Ordering::Acquire)) {
            continue;
        }
        let Ok((mut state, generation)) = registry.get_mut(target.entity()) else {
            continue;
        };
        if generation.value() != accepted.0 {
            continue;
        }
        let (success, message, pending_upload) = match &outcome.0 {
            Ok(output) => (true, output.message.clone(), output.pending_upload),
            Err(message) => (false, message.clone(), false),
        };
        let completion = VaultCompletion {
            success,
            message,
            pending_upload,
        };
        if is_sync {
            state.snapshot.sync_failed = !success;
            state.revision = state.revision.wrapping_add(1);
        }
        if let Some(webview) = context.webview
            && let Ok(mut subscriber) = subscribers.get_mut(webview)
        {
            super::SubscriberState(&mut subscriber).complete_operation(
                context.operation_id,
                context.kind,
                completion,
            );
        }
        state.dirty = true;
        state.loaded = false;
        state.generation = state.generation.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use bevy::tasks::IoTaskPool;
    use parking_lot::Mutex;

    use crate::state::VaultOperationKind;
    use crate::storage::GeneratedRecoveryKey;

    use super::*;

    #[test]
    fn recovery_key_is_consumed_once() {
        let mut recovery = VaultRecoveryState {
            pending_key: Some(GeneratedRecoveryKey::generate().unwrap()),
            ..Default::default()
        };

        assert!(recovery.pending_key.take().is_some());
        assert!(recovery.pending_key.take().is_none());
    }

    #[test]
    fn vault_operation_state_preserves_recovery_workflow() {
        let mut subscriber = VaultSubscriber::pending(3, VaultOperationKind::GenerateRecoveryKey);
        crate::host::SubscriberState(&mut subscriber).complete_operation(
            3,
            VaultOperationKind::GenerateRecoveryKey,
            VaultCompletion {
                success: true,
                message: "recovery-key".to_string(),
                pending_upload: false,
            },
        );
        assert_eq!(subscriber.state.generated_recovery_key, "recovery-key");

        crate::host::SubscriberState(&mut subscriber)
            .begin_operation(4, VaultOperationKind::CreateRecoveryKey);
        crate::host::SubscriberState(&mut subscriber).complete_operation(
            4,
            VaultOperationKind::CreateRecoveryKey,
            VaultCompletion {
                success: true,
                message: String::new(),
                pending_upload: true,
            },
        );

        assert!(subscriber.state.generated_recovery_key.is_empty());
        assert!(subscriber.state.recovery_upload_pending);
    }

    #[test]
    fn failed_recovery_key_creation_clears_consumed_displayed_key() {
        let mut subscriber = VaultSubscriber::pending(3, VaultOperationKind::GenerateRecoveryKey);
        crate::host::SubscriberState(&mut subscriber).complete_operation(
            3,
            VaultOperationKind::GenerateRecoveryKey,
            VaultCompletion {
                success: true,
                message: "recovery-key".to_string(),
                pending_upload: false,
            },
        );
        crate::host::SubscriberState(&mut subscriber)
            .begin_operation(4, VaultOperationKind::CreateRecoveryKey);
        crate::host::SubscriberState(&mut subscriber).complete_operation(
            4,
            VaultOperationKind::CreateRecoveryKey,
            VaultCompletion {
                success: false,
                message: "canceled".to_string(),
                pending_upload: false,
            },
        );
        assert!(subscriber.state.generated_recovery_key.is_empty());
    }

    #[test]
    fn automatic_sync_does_not_cancel_active_github_authorization() {
        IoTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut app = App::new();
        app.add_systems(Update, cancel_superseded);
        let canceled = Arc::new(AtomicBool::new(false));
        let (_sender, receiver) = mpsc::channel();
        let active_github = app
            .world_mut()
            .spawn((
                VaultOperationContext {
                    operation_id: 1,
                    webview: Some(Entity::PLACEHOLDER),
                    kind: VaultOperationKind::ConnectGithub,
                },
                VaultOperationRequest::new(VaultConnectGithubRequest),
                VaultOperationTask {
                    task: IoTaskPool::get().spawn(async { Err(String::new()) }),
                    progress: Mutex::new(receiver),
                    canceled: canceled.clone(),
                },
            ))
            .id();
        let auto_sync = app
            .world_mut()
            .spawn((
                PendingVaultOperation,
                VaultOperationContext {
                    operation_id: 2,
                    webview: None,
                    kind: VaultOperationKind::Sync,
                },
                VaultOperationRequest::new(VaultSyncRequest),
            ))
            .id();

        app.update();

        assert!(!canceled.load(Ordering::Acquire));
        assert!(app.world().get_entity(active_github).is_ok());
        assert!(app.world().get_entity(auto_sync).is_ok());
    }
}
