use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use parking_lot::Mutex;
use vmux_ecs::{
    Generation, JobWake, OperationBundle, OperationRetained, OperationTarget,
    OperationTargetRevision,
};
use vmux_window::dialog::FolderPickRequest;

use crate::driver::vault::CloudStorageIo;
use crate::state::{
    VaultAuthorization, VaultConnectCloudRequest, VaultConnectGithubRequest,
    VaultCreateRecoveryKeyRequest, VaultGenerateRecoveryKeyRequest,
};
use crate::storage::GeneratedRecoveryKey;

use super::super::key::{
    AcceptedStorage, KeyAdmission, KeyCanceled, KeyNamespace, KeyNamespacePort, KeyPermissions,
    VaultNamespace,
};
use super::super::{
    ReadyVaultOperation, VaultOperationOutput, VaultOperationRequest, VaultOperationTask,
    VaultRecoveryState, VaultRegistry, VaultStatusProjection,
};
use super::OperationPhase;

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                connect_github,
                generate_recovery_key,
                create_recovery_key,
                connect_cloud,
            )
                .chain()
                .in_set(OperationPhase::Dispatch),
        );
    }
}

fn connect_github(
    operations: Query<
        (Entity, &VaultOperationRequest<VaultConnectGithubRequest>),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let (keys, ingress) = KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.clone(),
        );
        let worker_storage = storage.clone();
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
            let result = worker_storage
                .connect_github_with_progress(
                    |code| {
                        progress(VaultAuthorization {
                            code,
                            url: "https://github.com/login/device".to_string(),
                        });
                    },
                    cancellation,
                )
                .map(VaultOperationOutput::message);
            if let Some(wake) = completion_wake {
                vmux_ecs::JobWakeOps(&wake).wake();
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
        (
            Entity,
            &VaultOperationRequest<VaultGenerateRecoveryKeyRequest>,
        ),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let (keys, ingress) = KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.clone(),
        );
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let task = IoTaskPool::get().spawn(async move {
            let result = GeneratedRecoveryKey::generate().map(|key| VaultOperationOutput {
                message: key.display().to_string(),
                pending_upload: false,
                generated_recovery_key: Some(key),
            });
            if let Some(wake) = completion_wake {
                vmux_ecs::JobWakeOps(&wake).wake();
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
        (
            Entity,
            &VaultOperationRequest<VaultCreateRecoveryKeyRequest>,
        ),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &mut VaultRecoveryState,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, mut recovery, captured)) =
        namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let (keys, ingress) = KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.clone(),
        );
        let worker_keys = keys.clone();
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let recovery_service = recovery.service.clone();
        let pending_key = recovery.pending_key.take();
        let task = IoTaskPool::get().spawn(async move {
            let result = pending_key
                .ok_or_else(|| "No Recovery Key has been generated for this Vault".to_string())
                .and_then(|key| recovery_service.create(key, &worker_keys))
                .map(|result| VaultOperationOutput {
                    message: String::new(),
                    pending_upload: result.pending_upload,
                    generated_recovery_key: None,
                });
            if let Some(wake) = completion_wake {
                vmux_ecs::JobWakeOps(&wake).wake();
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
        (Entity, &VaultOperationRequest<VaultConnectCloudRequest>),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let (keys, ingress) = KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.clone(),
        );
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let provider = request.0.provider.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = CloudStorageConnector(&provider)
                .connect()
                .await
                .map(VaultOperationOutput::message);
            if let Some(wake) = completion_wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.connect_cloud").running(),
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

struct CloudStorageConnector<'a>(&'a str);

impl CloudStorageConnector<'_> {
    async fn connect(&self) -> Result<String, String> {
        let provider = self.0;
        let roots = CloudStorageIo::roots(provider);
        match roots.as_slice() {
            [] => Err(format!("{provider} is not connected on this device")),
            [root] => Ok(root.to_string_lossy().into_owned()),
            roots => {
                let initial = roots
                    .first()
                    .and_then(|root| root.parent())
                    .unwrap_or_else(|| roots[0].as_path());
                let Some(folder) = vmux_window::dialog::NativeDialog::pick_folder(
                    FolderPickRequest::default().in_directory(initial),
                )
                .await
                .ok()
                .and_then(|result| result.0) else {
                    return Err(String::new());
                };
                let selected = folder.canonicalize().map_err(|error| error.to_string())?;
                if roots.iter().any(|root| {
                    root.canonicalize()
                        .is_ok_and(|root| selected == root || selected.starts_with(root))
                }) {
                    Ok(selected.to_string_lossy().into_owned())
                } else {
                    Err(format!("selected folder is not in {provider}"))
                }
            }
        }
    }
}
