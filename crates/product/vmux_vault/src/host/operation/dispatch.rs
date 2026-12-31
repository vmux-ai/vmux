use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::{
    Active, Generation, JobWake, OperationBundle, OperationRetained, OperationState,
    OperationTarget, OperationTargetRevision,
};
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec};

use crate::platform::CloudStorageQuery;
use crate::state::{
    VaultAuthorization, VaultConnectCloudRequest, VaultConnectGithubRequest,
    VaultCreateRecoveryKeyRequest, VaultGenerateRecoveryKeyRequest,
};
use crate::storage::{GeneratedRecoveryKey, GitHubConnect, RecoveryKeyCreation};
use zeroize::Zeroizing;

use super::super::key::{
    AcceptedStorage, KeyAdmission, KeyCanceled, KeyNamespace, KeyOrigin, KeyPermissions, KeyPortIo,
    VaultNamespace,
};
use super::super::process::VaultOperationOutcome;
use super::super::{
    KeyNamespaceRegistry, ReadyVaultOperation, VaultKeyNamespace, VaultOperationOutput,
    VaultOperationSpec, VaultOperationTask, VaultRecoveryState, VaultStatusProjection,
};
use super::OperationPhase;

pub(super) struct DispatchPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Start,
    Finish,
}

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Start, Step::Finish)
                .chain()
                .in_set(OperationPhase::Dispatch),
        )
        .add_systems(
            Update,
            (
                (
                    connect_github,
                    generate_recovery_key,
                    create_recovery_key,
                    connect_cloud,
                )
                    .chain()
                    .run_if(any_with_component::<ReadyVaultOperation>)
                    .in_set(Step::Start),
                finish_cloud_folder_pick
                    .run_if(any_with_component::<CloudFolderPick>)
                    .in_set(Step::Finish),
            ),
        );
    }
}

#[derive(Component)]
struct CloudFolderPick {
    dialog: Entity,
    provider: String,
    roots: Vec<PathBuf>,
}

fn connect_github(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultConnectGithubRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let Ok(mut admission) = admissions.get_mut(namespace) else {
            continue;
        };
        admission.0 = admission.0.wrapping_add(1).max(1);
        let KeyPortIo {
            port: keys,
            ingress,
        } = KeyPortIo::from((
            KeyOrigin {
                operation: entity,
                namespace,
                generation: generation.value,
                admission: admission.0,
            },
            wake.clone(),
        ));
        let completion_wake = wake.clone();
        let (sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let worker_canceled = canceled.clone();
        let progress = move |authorization| {
            if sender.send(authorization).is_ok()
                && let Some(wake) = &wake
            {
                wake.wake_by_ref();
            }
        };
        let cancellation = move || worker_canceled.load(Ordering::Acquire);
        let task = IoTaskPool::get().spawn(async move {
            let result = String::try_from(GitHubConnect {
                host: "github.com",
                progress: |code| {
                    progress(VaultAuthorization {
                        code,
                        url: "https://github.com/login/device".to_string(),
                    });
                },
                canceled: cancellation,
            })
            .map(VaultOperationOutput::from);
            if let Some(wake) = completion_wake {
                wake.wake();
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.connect_github").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(canceled.clone()),
                KeyPermissions {
                    load: false,
                    observe: false,
                    create: false,
                    store: false,
                },
                VaultOperationTask {
                    task,
                    progress: Mutex::new(receiver),
                    canceled,
                },
            ));
    }
}

fn generate_recovery_key(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultGenerateRecoveryKeyRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let Ok(mut admission) = admissions.get_mut(namespace) else {
            continue;
        };
        admission.0 = admission.0.wrapping_add(1).max(1);
        let KeyPortIo {
            port: keys,
            ingress,
        } = KeyPortIo::from((
            KeyOrigin {
                operation: entity,
                namespace,
                generation: generation.value,
                admission: admission.0,
            },
            wake.clone(),
        ));
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let task = IoTaskPool::get().spawn(async move {
            let result = GeneratedRecoveryKey::try_from(()).map(|key| VaultOperationOutput {
                message: Zeroizing::<String>::from(&key).to_string(),
                pending_upload: false,
                generated_recovery_key: Some(key),
            });
            if let Some(wake) = completion_wake {
                wake.wake();
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.generate_recovery_key").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(canceled.clone()),
                KeyPermissions {
                    load: false,
                    observe: false,
                    create: false,
                    store: false,
                },
                VaultOperationTask {
                    task,
                    progress: Mutex::new(receiver),
                    canceled,
                },
            ));
    }
}

fn create_recovery_key(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultCreateRecoveryKeyRequest>),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<(VaultKeyNamespace, &mut VaultRecoveryState), KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((ns, mut recovery)) = namespaces.single_mut() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let Ok(mut admission) = admissions.get_mut(namespace) else {
            continue;
        };
        admission.0 = admission.0.wrapping_add(1).max(1);
        let KeyPortIo {
            port: keys,
            ingress,
        } = KeyPortIo::from((
            KeyOrigin {
                operation: entity,
                namespace,
                generation: generation.value,
                admission: admission.0,
            },
            wake.clone(),
        ));
        let worker_keys = keys.clone();
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let recovery_service = recovery.service.clone();
        let pending_key = recovery.pending_key.take();
        let task = IoTaskPool::get().spawn(async move {
            let result = pending_key
                .ok_or_else(|| "No Recovery Key has been generated for this Vault".to_string())
                .and_then(|key| {
                    RecoveryKeyCreation::try_from((&recovery_service, key, &worker_keys))
                })
                .map(|result| VaultOperationOutput {
                    message: String::new(),
                    pending_upload: result.pending_upload,
                    generated_recovery_key: None,
                });
            if let Some(wake) = completion_wake {
                wake.wake();
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.create_recovery_key").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(canceled.clone()),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: false,
                    store: false,
                },
                VaultOperationTask {
                    task,
                    progress: Mutex::new(receiver),
                    canceled,
                },
            ));
    }
}

fn connect_cloud(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultConnectCloudRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<(Entity, &Generation<VaultNamespace>), KeyNamespaceRegistry>,
    env_config: Res<crate::platform::VaultEnvConfig>,
    mut commands: Commands,
) {
    let Ok((namespace, generation)) = namespaces.single() else {
        return;
    };
    for (entity, request) in &operations {
        let provider = request.0.provider.clone();
        let roots = Vec::from(CloudStorageQuery(provider.as_str(), env_config.as_ref()));
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands.entity(entity).remove::<ReadyVaultOperation>();
        match roots.as_slice() {
            [] => {
                commands.entity(entity).insert((
                    OperationTarget::new(namespace),
                    OperationTargetRevision(generation.value),
                    VaultOperationOutcome(Err(format!(
                        "{provider} is not connected on this device"
                    ))),
                ));
            }
            [root] => {
                commands.entity(entity).insert((
                    OperationTarget::new(namespace),
                    OperationTargetRevision(generation.value),
                    VaultOperationOutcome(Ok(VaultOperationOutput::from(
                        root.to_string_lossy().into_owned(),
                    ))),
                ));
            }
            _ => {
                let initial = roots
                    .first()
                    .and_then(|root| root.parent())
                    .unwrap_or_else(|| roots[0].as_path())
                    .to_path_buf();
                let dialog = commands
                    .spawn((
                        OperationBundle::named("vault.connect_cloud_folder"),
                        ChildOf(entity),
                        OperationTarget::new(namespace),
                        FolderPickSpec {
                            title: None,
                            directory: Some(initial),
                        },
                    ))
                    .id();
                commands.entity(entity).insert((
                    Active,
                    OperationTarget::new(namespace),
                    OperationTargetRevision(generation.value),
                    CloudFolderPick {
                        dialog,
                        provider,
                        roots,
                    },
                ));
            }
        }
    }
}

fn finish_cloud_folder_pick(
    pending: Query<(Entity, &CloudFolderPick)>,
    dialogs: Query<(&OperationState, Option<&FolderPickOutcome>)>,
    mut commands: Commands,
) {
    for (entity, pick) in &pending {
        let Ok((state, result)) = dialogs.get(pick.dialog) else {
            commands
                .entity(entity)
                .remove::<(Active, CloudFolderPick)>()
                .insert(VaultOperationOutcome(Err(String::new())));
            continue;
        };
        if matches!(state, OperationState::Pending | OperationState::Running) && result.is_none() {
            continue;
        }
        commands.entity(pick.dialog).try_despawn();
        let outcome = match result.and_then(|picked| picked.0.as_ref()) {
            None => Err(String::new()),
            Some(folder) => match folder.canonicalize() {
                Err(error) => Err(error.to_string()),
                Ok(selected) => {
                    if pick.roots.iter().any(|root| {
                        root.canonicalize()
                            .is_ok_and(|root| selected == root || selected.starts_with(root))
                    }) {
                        Ok(VaultOperationOutput::from(
                            selected.to_string_lossy().into_owned(),
                        ))
                    } else {
                        Err(format!("selected folder is not in {}", pick.provider))
                    }
                }
            },
        };
        commands
            .entity(entity)
            .remove::<(Active, CloudFolderPick)>()
            .insert(VaultOperationOutcome(outcome));
    }
}
