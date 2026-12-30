use super::super::key::{
    AcceptedStorage, KeyAdmission, KeyCanceled, KeyNamespace, KeyOrigin, KeyPermissions, KeyPortIo,
    VaultKey, VaultNamespace,
};
use super::super::process::{VaultOperationOutcome, VaultWake};
use super::super::{
    KeyNamespaceRegistry, ReadyVaultOperation, VaultKeyNamespace, VaultOperationSpec,
    VaultStatusProjection,
};
use super::{
    ConnectActive, ConnectCanceling, ConnectCreateMode, ConnectFolderMode, ConnectKeyLoan,
    ConnectPendingClaim, ConnectPhase, ConnectRemoteMode, ConnectResultMessage, FolderDialogTask,
};
use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectFolderRequest, VaultConnectRequest,
    VaultCreateCloudFolderRequest, VaultCreateRequest,
};
use crate::storage::RepositoryVisibility;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use vmux_ecs::{
    Active, Generation, JobWake, OperationBundle, OperationRetained, OperationTarget,
    OperationTargetRevision,
};
use vmux_window::dialog::FolderPickSpec;

pub(super) struct IntakePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Local,
    Cloud,
    Cancel,
}

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Local, Step::Cloud, Step::Cancel)
                .chain()
                .in_set(ConnectPhase::Intake),
        )
        .add_systems(
            Update,
            (
                (admit_create, admit_remote, admit_folder)
                    .chain()
                    .in_set(Step::Local),
                (admit_create_cloud_folder, admit_choose_cloud_folder)
                    .chain()
                    .in_set(Step::Cloud),
                cancel.in_set(Step::Cancel),
            ),
        );
    }
}

fn admit_create(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultCreateRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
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
            wake.0.clone(),
        ));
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
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn admit_remote(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultConnectRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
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
            wake.0.clone(),
        ));
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.connect").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn admit_folder(
    operations: Query<
        Entity,
        (
            With<VaultOperationSpec<VaultConnectFolderRequest>>,
            Added<ReadyVaultOperation>,
        ),
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    env_config: Res<crate::platform::VaultEnvConfig>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for entity in &operations {
        let storage = captured.0.clone();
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
            wake.0.clone(),
        ));
        let initial_dir = env_config
            .home_dir
            .as_ref()
            .map(|home| home.join("Library/CloudStorage"))
            .filter(|path| path.is_dir())
            .or_else(|| env_config.home_dir.clone());
        let mut dialog_request = FolderPickSpec::default();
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
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn admit_create_cloud_folder(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultCreateCloudFolderRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let storage = captured.0.clone();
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
            wake.0.clone(),
        ));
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
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn admit_choose_cloud_folder(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultChooseCloudFolderRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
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
            wake.0.clone(),
        ));
        let initial_root = PathBuf::from(&request.0.root);
        let mut dialog_request = FolderPickSpec::default();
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
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn cancel(
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    keys: Query<&Generation<VaultKey>, With<VaultKey>>,
    ops: Populated<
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
        let valid = !canceled.is_some_and(|flag| flag.0.load(Ordering::Acquire))
            && namespaces
                .get(target.entity())
                .is_ok_and(|generation| generation.value == accepted.0)
            && loan
                .and_then(|loan| loan.owner.zip(loan.generation))
                .is_none_or(|(owner, expected)| {
                    keys.get(owner)
                        .is_ok_and(|current| current.value == expected)
                });
        if valid {
            continue;
        }
        commands.entity(entity).insert(ConnectCanceling);
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
