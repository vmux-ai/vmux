use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use parking_lot::Mutex;
use vmux_ecs::{
    Generation, Operation, OperationRetained, OperationTarget, OperationTargetRevision,
};

use crate::state::{
    VaultAuthorization, VaultConnectCloudRequest, VaultConnectGithubRequest,
    VaultCreateRecoveryKeyRequest, VaultGenerateRecoveryKeyRequest,
};
use crate::storage::{GeneratedRecoveryKey, VaultRecovery, VaultStorage};

use super::super::key::{
    AcceptedStorage, KeyAdmission, KeyCanceled, KeyNamespace, KeyPermissions, KeyPort,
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
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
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
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
        };
        let cancellation = move || worker_canceled.load(Ordering::Acquire);
        let operation = connect_vault_github(worker_storage, progress, cancellation);
        let task = IoTaskPool::get().spawn(async move {
            let result = operation.await;
            if let Some(wake) = completion_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.connect_github").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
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

async fn connect_vault_github<F, C>(
    storage: VaultStorage,
    progress: F,
    canceled: C,
) -> Result<VaultOperationOutput, String>
where
    F: Fn(VaultAuthorization) + Send,
    C: Fn() -> bool + Send,
{
    let message = storage.connect_github_with_progress(
        |code| {
            progress(VaultAuthorization {
                code,
                url: "https://github.com/login/device".to_string(),
            });
        },
        canceled,
    )?;
    Ok(VaultOperationOutput::message(message))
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
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.clone(),
        );
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let operation = generate_vault_recovery_key();
        let task = IoTaskPool::get().spawn(async move {
            let result = operation.await;
            if let Some(wake) = completion_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.generate_recovery_key")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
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

async fn generate_vault_recovery_key() -> Result<VaultOperationOutput, String> {
    let key = GeneratedRecoveryKey::generate()?;
    Ok(VaultOperationOutput {
        message: key.display().to_string(),
        pending_upload: false,
        generated_recovery_key: Some(key),
    })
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
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, mut recovery, captured)) =
        namespaces.single_mut()
    else {
        return;
    };
    for (entity, _request) in &operations {
        let storage = captured.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.clone(),
        );
        let worker_keys = keys.clone();
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let operation =
            create_vault_recovery_key(worker_keys, recovery.service(), recovery.take_pending_key());
        let task = IoTaskPool::get().spawn(async move {
            let result = operation.await;
            if let Some(wake) = completion_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.create_recovery_key")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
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

async fn create_vault_recovery_key(
    keys: KeyPort,
    recovery: VaultRecovery,
    generated_recovery_key: Option<GeneratedRecoveryKey>,
) -> Result<VaultOperationOutput, String> {
    let key = generated_recovery_key
        .ok_or_else(|| "No Recovery Key has been generated for this Vault".to_string())?;
    let result = recovery.create(key, &keys)?;
    Ok(VaultOperationOutput {
        message: String::new(),
        pending_upload: result.pending_upload,
        generated_recovery_key: None,
    })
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
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.clone(),
        );
        let completion_wake = wake.clone();
        let (_sender, receiver) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let operation = connect_vault_cloud(request.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = operation.await;
            if let Some(wake) = completion_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.connect_cloud").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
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

async fn connect_vault_cloud(
    request: VaultConnectCloudRequest,
) -> Result<VaultOperationOutput, String> {
    let message = connect_cloud_storage(&request.provider).await?;
    Ok(VaultOperationOutput::message(message))
}

async fn connect_cloud_storage(provider: &str) -> Result<String, String> {
    let roots = cloud_storage_roots(provider);
    match roots.as_slice() {
        [] => Err(format!("{provider} is not connected on this device")),
        [root] => Ok(root.to_string_lossy().into_owned()),
        roots => {
            let initial = roots
                .first()
                .and_then(|root| root.parent())
                .unwrap_or_else(|| roots[0].as_path());
            let Some(folder) = rfd::AsyncFileDialog::new()
                .set_directory(initial)
                .pick_folder()
                .await
            else {
                return Err(String::new());
            };
            let selected = folder
                .path()
                .canonicalize()
                .map_err(|error| error.to_string())?;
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

fn cloud_storage_roots(provider: &str) -> Vec<std::path::PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
        return Vec::new();
    };
    let prefixes: &[&str] = match provider {
        "Google Drive" => &["GoogleDrive"],
        "Dropbox" => &["Dropbox"],
        "OneDrive" => &["OneDrive"],
        _ => return Vec::new(),
    };
    let mut roots = std::fs::read_dir(home.join("Library/CloudStorage"))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            prefixes.iter().any(|prefix| name.starts_with(prefix))
        })
        .map(|entry| {
            let root = entry.path();
            if provider == "Google Drive" && root.join("My Drive").is_dir() {
                root.join("My Drive")
            } else {
                root
            }
        })
        .collect::<Vec<_>>();
    for fallback in prefixes.iter().map(|prefix| home.join(prefix)) {
        if fallback.is_dir() {
            roots.push(fallback);
        }
    }
    roots.sort();
    roots.dedup();
    roots
}
