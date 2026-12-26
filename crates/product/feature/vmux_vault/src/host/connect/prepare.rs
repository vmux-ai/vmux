use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use std::task::Waker;
use vmux_ecs::{JobWake, OperationState, TaskPoll};
use vmux_window::dialog::FolderPickOutcome;

use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use crate::state::VaultChooseCloudFolderRequest;
use crate::storage::{BareFolderInit, VaultGhExec, VaultGitExec, VaultRepositoryPath};

use super::super::{VaultOperationSpec, key::AcceptedStorage};
use super::{
    ConnectActive, ConnectAfterInitGhCreate, ConnectCanceling, ConnectCommitMessage,
    ConnectCreateMode, ConnectEnsureRepo, ConnectFolderCheckBare, ConnectFolderInitBare,
    ConnectFolderMode, ConnectFolderTarget, ConnectGitTask, ConnectInitCheck, ConnectInitOnly,
    ConnectPendingClaim, ConnectPhase, ConnectReadPreviousOrigin, ConnectRemoteMode,
    ConnectRemoteUrl, ConnectResolveUrl, ConnectResultMessage, FolderDialogTask, FsUnitTask,
    RemoteRepositorySpec,
};

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                claim_repo,
                drain_folder_dialog,
                submit_folder_bare_check,
                drain_folder_bare_check,
                submit_folder_init_bare,
                drain_folder_init_bare,
                submit_ensure_repo,
                drain_ensure_repo,
                submit_resolve_url,
                drain_resolve_url,
            )
                .chain()
                .in_set(ConnectPhase::Prepare),
        );
    }
}

fn claim_repo(
    waiting: Query<
        (
            Entity,
            &AcceptedStorage,
            Option<&ConnectCreateMode>,
            Option<&ConnectRemoteMode>,
            Option<&ConnectFolderMode>,
            Has<ConnectInitOnly>,
            &VaultWake,
        ),
        (
            With<ConnectPendingClaim>,
            Without<RepoClaim>,
            Without<ConnectCanceling>,
        ),
    >,
    existing: Query<&RepoClaim>,
    mut commands: Commands,
) {
    let mut newly_claimed: Vec<RepoClaim> = Vec::new();
    for (entity, storage, create_mode, remote_mode, folder_mode, init_only, wake) in &waiting {
        let claim = RepoClaim {
            root: storage.0.root().to_path_buf(),
            repository: storage.0.repository().to_path_buf(),
        };
        if existing
            .iter()
            .chain(&newly_claimed)
            .any(|other| claim.root == other.root || claim.repository == other.repository)
        {
            continue;
        }
        newly_claimed.push(claim.clone());
        commands
            .entity(entity)
            .remove::<ConnectPendingClaim>()
            .insert(claim);
        if init_only {
            commands.entity(entity).insert((
                ConnectCommitMessage("Initialize vmux Vault".to_string()),
                ConnectEnsureRepo,
            ));
        } else if let Some(folder_mode) = folder_mode {
            let remote = if folder_mode.folder.extension().is_some_and(|e| e == "git") {
                folder_mode.folder.clone()
            } else {
                folder_mode.folder.join("vmux-vault.git")
            };
            if folder_mode.require_existing && !remote.exists() {
                let err = "selected folder does not contain a Vault".to_string();
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(err)));
            } else if remote.exists() {
                commands
                    .entity(entity)
                    .insert((ConnectFolderTarget(remote), ConnectFolderCheckBare));
            } else {
                commands
                    .entity(entity)
                    .insert((ConnectFolderTarget(remote), ConnectFolderInitBare));
            }
        } else if create_mode.is_some() {
            commands.entity(entity).insert((
                ConnectAfterInitGhCreate,
                ConnectCommitMessage("Initialize vmux Vault".to_string()),
                ConnectEnsureRepo,
            ));
        } else if let Some(remote_mode) = remote_mode {
            let trimmed = remote_mode.0.trim();
            if trimmed.is_empty() {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(
                        "repository is required".to_string()
                    )));
            } else {
                commands.entity(entity).insert(ConnectEnsureRepo);
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_folder_dialog(
    ops: Populated<(
        Entity,
        &VaultWake,
        Has<ConnectCanceling>,
        Has<VaultOperationSpec<VaultChooseCloudFolderRequest>>,
        &FolderDialogTask,
    )>,
    dialogs: Query<(Option<&FolderPickOutcome>, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, wake, canceling, require_existing, dialog) in &ops {
        if canceling {
            commands.entity(dialog.0).try_despawn();
            commands.entity(entity).remove::<FolderDialogTask>();
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let Ok((result, state)) = dialogs.get(dialog.0) else {
            commands
                .entity(entity)
                .remove::<(FolderDialogTask, ConnectActive)>()
                .insert(VaultOperationOutcome(Err(String::new())));
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        };
        let picked = match result {
            Some(result) => Some(result.0.clone()),
            None if !matches!(state, OperationState::Pending | OperationState::Running) => {
                Some(None)
            }
            None => None,
        };
        let Some(picked) = picked else {
            continue;
        };
        commands.entity(dialog.0).try_despawn();
        commands.entity(entity).remove::<FolderDialogTask>();
        match picked {
            Some(folder) => {
                commands.entity(entity).insert((
                    ConnectFolderMode {
                        folder,
                        require_existing,
                    },
                    ConnectPendingClaim,
                ));
            }
            None => {
                commands
                    .entity(entity)
                    .remove::<ConnectActive>()
                    .insert(VaultOperationOutcome(Err(String::new())));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
fn submit_folder_bare_check(
    ops: Populated<
        (Entity, &ConnectFolderTarget, &VaultWake),
        (
            With<ConnectFolderCheckBare>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, remote, wake) in &ops {
        let args = [
            "--git-dir",
            &remote.0.to_string_lossy(),
            "rev-parse",
            "--is-bare-repository",
        ]
        .map(str::to_string)
        .to_vec();
        let exec = VaultGitExec { dir: None, args };
        let task = GitProcessTask::from((wake, job_wake.as_deref(), exec));
        commands.entity(entity).insert(task);
    }
}

fn drain_folder_bare_check(
    mut ops: Populated<
        (
            Entity,
            &ConnectFolderTarget,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectFolderCheckBare>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectFolderCheckBare)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(bare) if bare == "true" => {
                let remote_str = remote.0.to_string_lossy().into_owned();
                commands.entity(entity).insert((
                    ConnectRemoteMode(remote_str.clone()),
                    ConnectResultMessage(remote_str),
                    ConnectEnsureRepo,
                ));
            }
            Ok(_) => {
                let err = "selected folder is not a Vault repository".to_string();
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(err)));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_folder_init_bare(
    ops: Populated<
        (Entity, &ConnectFolderMode, &ConnectFolderTarget, &VaultWake),
        (
            With<ConnectFolderInitBare>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, mode, remote, wake) in &ops {
        let folder = mode.folder.clone();
        let remote_arg = remote.0.to_string_lossy().into_owned();
        let wake = wake
            .0
            .clone()
            .or_else(|| job_wake.as_deref().map(|w| w.0.clone()));
        let task = GitProcessTask(IoTaskPool::get().spawn(async move {
            let output = BareFolderInit {
                folder: &folder,
                remote_arg: &remote_arg,
            }
            .run()?;
            if let Some(wake) = wake {
                wake.wake();
            }
            Ok(ProcessOutcome::from_output(output))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_folder_init_bare(
    mut ops: Populated<
        (
            Entity,
            &ConnectFolderTarget,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectFolderInitBare>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectFolderInitBare)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                let remote_str = remote.0.to_string_lossy().into_owned();
                commands.entity(entity).insert((
                    ConnectRemoteMode(remote_str.clone()),
                    ConnectResultMessage(remote_str),
                    ConnectEnsureRepo,
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_ensure_repo(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectEnsureRepo>,
            Without<FsUnitTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let repository = storage.0.repository().to_path_buf();
        let task = FsUnitTask::from((wake, job_wake.as_deref(), move || {
            VaultRepositoryPath::at(&repository).ensure()
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_ensure_repo(
    mut ops: Populated<
        (
            Entity,
            Has<ConnectAfterInitGhCreate>,
            Has<ConnectInitOnly>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut FsUnitTask,
        ),
        With<ConnectEnsureRepo>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, is_create, init_only, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(FsUnitTask, ConnectEnsureRepo)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(()) => {
                if is_create || init_only {
                    commands.entity(entity).insert(ConnectInitCheck);
                } else {
                    commands.entity(entity).insert(ConnectResolveUrl);
                }
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_resolve_url(
    ops: Populated<
        (Entity, &ConnectRemoteMode, &VaultWake),
        (
            With<ConnectResolveUrl>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, mode, wake) in &ops {
        let repository = mode.0.trim();
        let spec = RemoteRepositorySpec(repository);
        if !spec.is_valid() {
            let err = "invalid Vault repository specification".to_string();
            commands
                .entity(entity)
                .remove::<(ConnectResolveUrl, ConnectActive, RepoClaim)>()
                .insert(VaultOperationOutcome(Err(err)));
            wake.0
                .as_ref()
                .or(job_wake.as_deref().map(|w| &w.0))
                .unwrap_or(Waker::noop())
                .wake_by_ref();
            continue;
        }
        if spec.is_direct_url() {
            commands
                .entity(entity)
                .remove::<ConnectResolveUrl>()
                .insert((
                    ConnectRemoteUrl(repository.into()),
                    ConnectReadPreviousOrigin,
                ));
            wake.0
                .as_ref()
                .or(job_wake.as_deref().map(|w| &w.0))
                .unwrap_or(Waker::noop())
                .wake_by_ref();
            continue;
        }
        let args = [
            "repo", "view", "--json", "url", "--jq", ".url", "--", repository,
        ]
        .map(str::to_string)
        .to_vec();
        let exec = VaultGhExec { dir: None, args };
        let task = GitProcessTask::from((wake, job_wake.as_deref(), exec));
        commands.entity(entity).insert(task);
    }
}

fn drain_resolve_url(
    mut ops: Populated<ConnectGitTask, With<ConnectResolveUrl>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectResolveUrl)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let resolved = result.and_then(ProcessOutcome::text).and_then(|url| {
            let trimmed = url.trim();
            let spec = RemoteRepositorySpec(trimmed);
            (spec.is_valid() && spec.is_direct_url())
                .then(|| trimmed.to_string())
                .ok_or_else(|| "invalid Vault repository specification".to_string())
        });
        match resolved {
            Ok(url) => {
                commands
                    .entity(entity)
                    .insert((ConnectRemoteUrl(url), ConnectReadPreviousOrigin));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
