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
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vmux_ecs::{
    Generation, JobWake, OperationBundle, OperationRetained, OperationTarget,
    OperationTargetRevision,
};
use vmux_window::dialog::FolderPickRequest;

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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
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
                OperationBundle::named("vault.create").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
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
        crate::driver::vault::VaultWakeHandle(&wake).notify();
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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.connect").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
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
        crate::driver::vault::VaultWakeHandle(&wake).notify();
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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for entity in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let initial_dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Library/CloudStorage"))
            .filter(|path| path.is_dir())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let mut dialog_request = FolderPickRequest::default();
        if let Some(initial_dir) = initial_dir {
            dialog_request = dialog_request.in_directory(initial_dir);
        }
        let dialog = commands
            .spawn((
                OperationBundle::named("vault.connect_folder.dialog"),
                dialog_request,
            ))
            .id();
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.connect_folder").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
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
        crate::driver::vault::VaultWakeHandle(&wake).notify();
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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for (entity, request) in &operations {
        let folder_name = request.0.folder_name.trim();
        let mut components = Path::new(folder_name).components();
        let valid_folder = matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(_)), None)
        ) && !folder_name.starts_with('-');
        let root_path = Path::new(&request.0.root);
        if !valid_folder || !root_path.is_absolute() || !root_path.is_dir() {
            commands
                .entity(entity)
                .remove::<ReadyVaultOperation>()
                .insert((
                    OperationTarget::new(namespace),
                    OperationTargetRevision(generation.value),
                    VaultOperationOutcome(Err(
                        "invalid Vault cloud folder name or root".to_string()
                    )),
                ));
            crate::driver::vault::VaultWakeHandle(&wake).notify();
            continue;
        }
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let folder = root_path.join(folder_name);
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.create_cloud_folder").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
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
        crate::driver::vault::VaultWakeHandle(&wake).notify();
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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let initial_root = PathBuf::from(&request.0.root);
        let mut dialog_request = FolderPickRequest::default();
        if initial_root.is_dir() {
            dialog_request = dialog_request.in_directory(initial_root);
        }
        let dialog = commands
            .spawn((
                OperationBundle::named("vault.choose_cloud_folder.dialog"),
                dialog_request,
            ))
            .id();
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.choose_cloud_folder").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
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
        crate::driver::vault::VaultWakeHandle(&wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
