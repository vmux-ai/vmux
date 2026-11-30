use super::super::key::{
    AcceptedStorage, KeyAdmission, KeyCanceled, KeyNamespace, KeyPermissions, VaultNamespace,
};
use super::super::{
    ReadyVaultOperation, VaultOperationRequest, VaultRegistry, VaultStatusProjection,
};
use super::{
    ConnectActive, ConnectCanceling, ConnectCreateMode, ConnectFolderMode, ConnectKeyLoan,
    ConnectPendingClaim, ConnectPhase, ConnectRemoteMode, ConnectResultMessage, ConnectValidity,
    FolderDialogTask,
};
use crate::driver::vault::{ActiveVaultOperation, VaultOperationOutcome, VaultWake};
use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectFolderRequest, VaultConnectRequest,
    VaultCreateCloudFolderRequest, VaultCreateRequest,
};
use crate::storage::RepositoryVisibility;
use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vmux_ecs::{
    Generation, Operation, OperationRetained, OperationTarget, OperationTargetRevision,
};

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                admit_create,
                admit_remote,
                admit_folder,
                admit_create_cloud_folder,
                admit_choose_cloud_folder,
                cancel,
            )
                .chain()
                .in_set(ConnectPhase::Intake),
        );
    }
}

fn admit_create(
    operations: Query<
        (Entity, &VaultOperationRequest<VaultCreateRequest>),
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
    let wake = VaultWake::from_proxy(proxy.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let visibility = if request.0.private {
            RepositoryVisibility::Private
        } else {
            RepositoryVisibility::Public
        };
        let repository = if request.0.repository.trim().is_empty() {
            "vmux-vault".to_string()
        } else {
            request.0.repository.trim().to_string()
        };
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.create").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
                ActiveVaultOperation,
                ConnectActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: true,
                    store: true,
                },
                wake.clone(),
                ConnectCreateMode {
                    repository: repository.clone(),
                    visibility,
                },
                ConnectResultMessage(repository),
                ConnectPendingClaim,
            ));
        wake.notify();
    }
}

fn admit_remote(
    operations: Query<
        (Entity, &VaultOperationRequest<VaultConnectRequest>),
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
    let wake = VaultWake::from_proxy(proxy.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.0.clone(),
        );
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.connect").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
                ActiveVaultOperation,
                ConnectActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: true,
                    store: true,
                },
                wake.clone(),
                ConnectRemoteMode(request.0.repository.clone()),
                ConnectPendingClaim,
            ));
        wake.notify();
    }
}

fn admit_folder(
    operations: Query<
        Entity,
        (
            With<VaultOperationRequest<VaultConnectFolderRequest>>,
            Added<ReadyVaultOperation>,
        ),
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
    let wake = VaultWake::from_proxy(proxy.as_deref());
    for entity in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let dialog_wake = wake.0.clone();
        let dialog = IoTaskPool::get().spawn(async move {
            let initial_dir = std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join("Library/CloudStorage"))
                .filter(|path| path.is_dir())
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from));
            let mut dialog = rfd::AsyncFileDialog::new();
            if let Some(initial_dir) = initial_dir {
                dialog = dialog.set_directory(initial_dir);
            }
            let result = match dialog.pick_folder().await {
                Some(folder) => Ok(folder.path().to_path_buf()),
                None => Err(String::new()),
            };
            if let Some(wake) = dialog_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.connect_folder").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
                ActiveVaultOperation,
                ConnectActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: true,
                    store: true,
                },
                wake.clone(),
                FolderDialogTask(dialog),
            ));
    }
}

fn admit_create_cloud_folder(
    operations: Query<
        (
            Entity,
            &VaultOperationRequest<VaultCreateCloudFolderRequest>,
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
    let wake = VaultWake::from_proxy(proxy.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let folder = Path::new(&request.0.root).join(&request.0.folder_name);
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.create_cloud_folder")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
                ActiveVaultOperation,
                ConnectActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: true,
                    store: true,
                },
                wake.clone(),
                ConnectFolderMode {
                    folder,
                    require_existing: false,
                },
                ConnectPendingClaim,
            ));
        wake.notify();
    }
}

fn admit_choose_cloud_folder(
    operations: Query<
        (
            Entity,
            &VaultOperationRequest<VaultChooseCloudFolderRequest>,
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
    let wake = VaultWake::from_proxy(proxy.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = access.port(
            namespace,
            generation.value(),
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let initial_root = PathBuf::from(&request.0.root);
        let dialog_wake = wake.0.clone();
        let dialog = IoTaskPool::get().spawn(async move {
            let mut dialog = rfd::AsyncFileDialog::new();
            if initial_root.is_dir() {
                dialog = dialog.set_directory(initial_root);
            }
            let result = match dialog.pick_folder().await {
                Some(folder) => Ok(folder.path().to_path_buf()),
                None => Err(String::new()),
            };
            if let Some(wake) = dialog_wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        });
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.choose_cloud_folder")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value()),
                ActiveVaultOperation,
                ConnectActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: true,
                    store: true,
                },
                wake.clone(),
                FolderDialogTask(dialog),
            ));
    }
}

fn cancel(
    validity: ConnectValidity,
    ops: Query<
        (
            Entity,
            &OperationTarget,
            &OperationTargetRevision,
            Option<&KeyCanceled>,
            Option<&ConnectKeyLoan>,
            &VaultWake,
        ),
        (
            With<ConnectActive>,
            Without<ConnectCanceling>,
            Without<VaultOperationOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, target, accepted, canceled, loan, wake) in &ops {
        if validity.valid(target, accepted, canceled, loan) {
            continue;
        }
        commands.entity(entity).insert(ConnectCanceling);
        wake.notify();
    }
}
