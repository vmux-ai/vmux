use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    Active, Generation, JobWake, OperationTarget, OperationTargetRevision, TaskPoll,
    UiIpcEventPlugin,
};
use vmux_window::dialog::{NativeDialogPlugin, NativeDialogSet};

use super::process::VaultOperationOutcome;
use crate::state::{
    VaultChooseCloudFolderRequest, VaultCompletion, VaultConnectCloudRequest,
    VaultConnectFolderRequest, VaultConnectGithubRequest, VaultConnectRequest,
    VaultCreateCloudFolderRequest, VaultCreateRecoveryKeyRequest, VaultCreateRequest,
    VaultGenerateRecoveryKeyRequest, VaultOperationKind, VaultOperationState, VaultSyncRequest,
    VaultUnlockRecoveryKeyRequest,
};

use super::key::{KeyCanceled, VaultNamespace};
use super::{
    OperationPlugin, OperationSet, PendingVaultOperation, ReadyVaultOperation, RuntimeSet,
    VaultOperationContext, VaultOperationOutput, VaultOperationSpec, VaultOperationTask,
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
        if !app
            .world()
            .contains_resource::<crate::platform::VaultEnvConfig>()
        {
            app.insert_resource(crate::platform::VaultEnvConfig::from(()));
        }
        app.add_plugins((
            NativeDialogPlugin,
            UiIpcEventPlugin::<(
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
                .after(NativeDialogSet::Collect)
                .after(RuntimeSet)
                .in_set(OperationSet),
        )
        .add_observer(record_completion)
        .add_systems(
            Update,
            (cancel_superseded, start)
                .chain()
                .in_set(OperationPhase::Prepare)
                .run_if(any_with_component::<PendingVaultOperation>),
        )
        .add_systems(
            Update,
            (
                drain.run_if(any_with_component::<VaultOperationTask>),
                drain_outcomes.run_if(any_with_component::<VaultOperationOutcome>),
            )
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

#[derive(EntityEvent)]
struct VaultOperationCompleted {
    #[event_target]
    webview: Entity,
    operation_id: u64,
    kind: VaultOperationKind,
    completion: VaultCompletion,
}

fn record_completion(
    trigger: On<VaultOperationCompleted>,
    mut subscribers: Query<&mut VaultSubscriber>,
) {
    let event = trigger.event();
    let Ok(mut subscriber) = subscribers.get_mut(event.webview) else {
        return;
    };
    let mut completion = event.completion.clone();
    if completion.success {
        match event.kind {
            VaultOperationKind::Sync => {
                subscriber.state.recovery_upload_pending = false;
            }
            VaultOperationKind::GenerateRecoveryKey => {
                subscriber
                    .state
                    .generated_recovery_key
                    .clone_from(&completion.message);
                completion.message.clear();
            }
            VaultOperationKind::CreateRecoveryKey => {
                subscriber.state.generated_recovery_key.clear();
                subscriber.state.recovery_upload_pending = completion.pending_upload;
            }
            VaultOperationKind::ConnectCloud => {
                subscriber.state.cloud_root.clone_from(&completion.message);
            }
            _ => {}
        }
    } else if event.kind == VaultOperationKind::CreateRecoveryKey {
        subscriber.state.generated_recovery_key.clear();
    }
    let Some(operation) = subscriber.state.operation.as_mut() else {
        return;
    };
    if operation.operation_id != event.operation_id {
        return;
    }
    operation.state = VaultOperationState::Completed(completion);
    subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
}

fn cancel_superseded(
    incoming: Query<
        (
            Entity,
            &VaultOperationContext,
            Has<VaultOperationSpec<VaultConnectGithubRequest>>,
        ),
        Added<PendingVaultOperation>,
    >,
    pending: Query<
        (
            Entity,
            &VaultOperationContext,
            Has<VaultOperationSpec<VaultConnectGithubRequest>>,
        ),
        With<PendingVaultOperation>,
    >,
    active: Query<
        (Entity, &VaultOperationContext, Option<&VaultOperationTask>),
        (
            With<VaultOperationSpec<VaultConnectGithubRequest>>,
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
    for (entity, context, task) in &active {
        if let Some(task) = task {
            task.canceled.store(true, Ordering::Release);
        } else {
            if let Some(webview) = context.webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: VaultCompletion {
                        success: false,
                        message: "canceled".to_string(),
                        pending_upload: false,
                    },
                });
            }
            commands.entity(entity).despawn();
        }
    }
    for (entity, context, queued_github) in &pending {
        if context.webview.is_none() {
            continue;
        }
        if entity != latest && (connecting || (github && queued_github)) {
            if let Some(webview) = context.webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: VaultCompletion {
                        success: false,
                        message: "canceled".to_string(),
                        pending_upload: false,
                    },
                });
            }
            commands.entity(entity).despawn();
        }
    }
}

fn start(
    pending: Query<(Entity, &VaultOperationContext), With<PendingVaultOperation>>,
    tasks: Query<(), With<VaultOperationTask>>,
    active: Query<(), (With<VaultOperationContext>, With<Active>)>,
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
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn drain(
    mut operations: Query<(
        Entity,
        &VaultOperationContext,
        &OperationTarget,
        &OperationTargetRevision,
        &mut VaultOperationTask,
        Has<VaultOperationSpec<VaultSyncRequest>>,
        Has<VaultOperationSpec<VaultConnectGithubRequest>>,
    )>,
    mut registry: Query<(
        &mut VaultRegistry,
        &mut VaultRecoveryState,
        &Generation<VaultNamespace>,
    )>,
    mut subscribers: Query<&mut VaultSubscriber>,
    wake: Option<Res<JobWake>>,
    mut stack_requests: MessageWriter<vmux_contract::OpenRequest>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, context, target, accepted, mut task, is_sync, is_github) in &mut operations {
        let valid = registry
            .get(target.entity())
            .is_ok_and(|(_, _, g)| g.value == accepted.0)
            && !task.canceled.load(Ordering::Acquire);
        let webview = context.webview;
        while let Ok(progress) = task
            .progress
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
        {
            if valid
                && let Some(webview) = webview
                && let Ok(mut subscriber) = subscribers.get_mut(webview)
                && let Some(operation) = subscriber.state.operation.as_mut()
                && operation.operation_id == context.operation_id
            {
                stack_requests.write(vmux_contract::OpenRequest {
                    url: Some(progress.url.clone()),
                    policy: vmux_contract::OpenPolicy::ReplaceStartup,
                });
                operation.state = VaultOperationState::Authorizing(progress);
                subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
            }
        }
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        let canceled_completion = VaultCompletion {
            success: false,
            message: "canceled".to_string(),
            pending_upload: false,
        };
        let Ok((mut state, mut recovery, generation)) = registry.get_mut(target.entity()) else {
            if let Some(webview) = webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: canceled_completion,
                });
            }
            continue;
        };
        if !valid || generation.value != accepted.0 {
            if let Some(webview) = webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: canceled_completion,
                });
            }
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
        if let Some(webview) = webview {
            commands.trigger(VaultOperationCompleted {
                webview,
                operation_id: context.operation_id,
                kind: context.kind,
                completion,
            });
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
        Has<VaultOperationSpec<VaultSyncRequest>>,
    )>,
    mut registry: Query<(&mut VaultRegistry, &Generation<VaultNamespace>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, context, target, accepted, outcome, canceled, is_sync) in &operations {
        commands.entity(entity).despawn();
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        let canceled_completion = VaultCompletion {
            success: false,
            message: "canceled".to_string(),
            pending_upload: false,
        };
        let Ok((mut state, generation)) = registry.get_mut(target.entity()) else {
            if let Some(webview) = context.webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: canceled_completion,
                });
            }
            continue;
        };
        if canceled.is_some_and(|flag| flag.0.load(Ordering::Acquire))
            || generation.value != accepted.0
        {
            if let Some(webview) = context.webview {
                commands.trigger(VaultOperationCompleted {
                    webview,
                    operation_id: context.operation_id,
                    kind: context.kind,
                    completion: canceled_completion,
                });
            }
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
        if let Some(webview) = context.webview {
            commands.trigger(VaultOperationCompleted {
                webview,
                operation_id: context.operation_id,
                kind: context.kind,
                completion,
            });
        }
        state.dirty = true;
        state.loaded = false;
        state.generation = state.generation.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use bevy_tasks::IoTaskPool;

    use crate::host::connect::ConnectionPlugin;
    use crate::host::key::{
        AcceptedStorage, KeyAdmission, KeyAuthorityPlugin, KeyNamespace, VaultKey,
    };
    use crate::host::sync::SyncPlugin;
    use crate::state::VaultOperationKind;
    use crate::storage::GeneratedRecoveryKey;
    use crate::storage::keys::NativeKeyAccess;
    use vmux_test::{Driver, JobWake as TestJobWake, TempDir};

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
        let mut world = World::new();
        world.add_observer(record_completion);
        let webview = world
            .spawn(VaultSubscriber::from((
                3,
                VaultOperationKind::GenerateRecoveryKey,
            )))
            .id();
        world.trigger(VaultOperationCompleted {
            webview,
            operation_id: 3,
            kind: VaultOperationKind::GenerateRecoveryKey,
            completion: VaultCompletion {
                success: true,
                message: "recovery-key".to_string(),
                pending_upload: false,
            },
        });
        let subscriber = world.get::<VaultSubscriber>(webview).unwrap();
        assert_eq!(subscriber.state.generated_recovery_key, "recovery-key");
        assert!(
            subscriber
                .state
                .operation
                .as_ref()
                .and_then(|op| op.completion())
                .is_some_and(|completion| completion.message.is_empty())
        );

        let mut subscriber = world.get_mut::<VaultSubscriber>(webview).unwrap();
        subscriber.state.operation = Some(crate::state::VaultOperation::pending(
            4,
            VaultOperationKind::CreateRecoveryKey,
        ));
        world.trigger(VaultOperationCompleted {
            webview,
            operation_id: 4,
            kind: VaultOperationKind::CreateRecoveryKey,
            completion: VaultCompletion {
                success: true,
                message: String::new(),
                pending_upload: true,
            },
        });

        let subscriber = world.get::<VaultSubscriber>(webview).unwrap();
        assert!(subscriber.state.generated_recovery_key.is_empty());
        assert!(subscriber.state.recovery_upload_pending);
    }

    #[test]
    fn failed_recovery_key_creation_clears_consumed_displayed_key() {
        let mut world = World::new();
        world.add_observer(record_completion);
        let webview = world
            .spawn(VaultSubscriber::from((
                3,
                VaultOperationKind::GenerateRecoveryKey,
            )))
            .id();
        world.trigger(VaultOperationCompleted {
            webview,
            operation_id: 3,
            kind: VaultOperationKind::GenerateRecoveryKey,
            completion: VaultCompletion {
                success: true,
                message: "recovery-key".to_string(),
                pending_upload: false,
            },
        });
        world
            .get_mut::<VaultSubscriber>(webview)
            .unwrap()
            .state
            .operation = Some(crate::state::VaultOperation::pending(
            4,
            VaultOperationKind::CreateRecoveryKey,
        ));
        world.trigger(VaultOperationCompleted {
            webview,
            operation_id: 4,
            kind: VaultOperationKind::CreateRecoveryKey,
            completion: VaultCompletion {
                success: false,
                message: "canceled".to_string(),
                pending_upload: false,
            },
        });
        assert!(
            world
                .get::<VaultSubscriber>(webview)
                .unwrap()
                .state
                .generated_recovery_key
                .is_empty()
        );
    }

    #[test]
    fn automatic_sync_does_not_cancel_active_github_authorization() {
        IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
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
                VaultOperationSpec::new(VaultConnectGithubRequest),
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
                VaultOperationSpec::new(VaultSyncRequest),
            ))
            .id();

        app.update();

        assert!(!canceled.load(Ordering::Acquire));
        assert!(app.world().get_entity(active_github).is_ok());
        assert!(app.world().get_entity(auto_sync).is_ok());
    }

    #[test]
    fn invalid_create_cloud_folder_completes_through_drain_outcomes_and_wakes() {
        let (wake, wakes) = TestJobWake::channel(8);
        let root = TempDir::new("vmux-vault-op-folder").unwrap();
        let storage = crate::storage::VaultStorage {
            root: root.path().to_path_buf(),
            repository: root.join(".vmux-vault"),
        };
        let mut app = App::new();
        app.insert_resource(wake)
            .add_message::<vmux_contract::OpenRequest>()
            .add_plugins((
                vmux_ecs::GenerationPlugin::<VaultNamespace>::default(),
                vmux_ecs::GenerationPlugin::<VaultKey>::default(),
                KeyAuthorityPlugin,
                SyncPlugin,
                ConnectionPlugin,
                OperationPlugin,
            ));
        app.world_mut().spawn((
            VaultRegistry::default(),
            KeyNamespace(NativeKeyAccess::current()),
            Generation::<VaultNamespace>::default(),
            KeyAdmission::default(),
            AcceptedStorage(storage),
        ));
        let webview = app
            .world_mut()
            .spawn(VaultSubscriber::from((
                7,
                VaultOperationKind::CreateCloudFolder,
            )))
            .id();
        let op = app
            .world_mut()
            .spawn((
                ReadyVaultOperation,
                VaultOperationContext {
                    operation_id: 7,
                    webview: Some(webview),
                    kind: VaultOperationKind::CreateCloudFolder,
                },
                VaultOperationSpec::new(VaultCreateCloudFolderRequest {
                    root: root.path().to_string_lossy().into_owned(),
                    folder_name: "../invalid".to_string(),
                }),
            ))
            .id();

        app.update();

        assert!(app.world().get_entity(op).is_err());
        let subscriber = app.world().get::<VaultSubscriber>(webview).unwrap();
        let operation = subscriber.state.operation.as_ref().unwrap();
        let crate::state::VaultOperationState::Completed(completion) = &operation.state else {
            panic!(
                "expected failed completion state, got {:?}",
                operation.state
            );
        };
        assert!(!completion.success);
        assert!(completion.message.contains("invalid Vault cloud folder"));
        assert!(wakes.try_recv().is_ok());
    }

    #[test]
    fn drain_wakes_job_loop_when_operation_finishes() {
        IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let (wake, wakes) = TestJobWake::channel(8);
        let mut app = App::new();
        app.insert_resource(wake)
            .add_message::<vmux_contract::OpenRequest>()
            .add_systems(Update, drain);
        let namespace = app
            .world_mut()
            .spawn((
                VaultRegistry {
                    dirty: false,
                    loaded: true,
                    ..Default::default()
                },
                VaultRecoveryState::default(),
                Generation::<VaultNamespace>::default(),
            ))
            .id();
        let (_sender, receiver) = mpsc::channel();
        let task =
            IoTaskPool::get().spawn(async { Ok(VaultOperationOutput::message("ok".into())) });
        let op = app
            .world_mut()
            .spawn((
                VaultOperationContext {
                    operation_id: 1,
                    webview: None,
                    kind: VaultOperationKind::Sync,
                },
                OperationTarget::new(namespace),
                OperationTargetRevision(0),
                VaultOperationTask {
                    task,
                    progress: Mutex::new(receiver),
                    canceled: Arc::new(AtomicBool::new(false)),
                },
            ))
            .id();

        Driver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get_entity(op).is_err()
            })
            .unwrap();

        assert!(app.world().get::<VaultRegistry>(namespace).unwrap().dirty);
        assert!(wakes.try_recv().is_ok());
    }
}
