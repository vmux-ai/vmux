use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use vmux_ecs::OperationState;
use vmux_window::dialog::FolderPickResult;

use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use crate::state::VaultChooseCloudFolderRequest;
use crate::storage::VaultRepositoryPath;

use super::super::VaultOperationRequest;
use super::super::key::AcceptedStorage;
use super::{
    ConnectActive, ConnectAfterInitGhCreate, ConnectCanceling, ConnectCommitMessage,
    ConnectCreateMode, ConnectEnsureRepo, ConnectFolderCheckBare, ConnectFolderInitBare,
    ConnectFolderMode, ConnectFolderTarget, ConnectInitCheck, ConnectInitOnly, ConnectPendingClaim,
    ConnectPhase, ConnectReadPreviousOrigin, ConnectRemoteMode, ConnectRemoteUrl,
    ConnectResolveUrl, ConnectResultMessage, FolderDialogTask, FsUnitTask,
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
        if existing.iter().any(|other| claim.conflicts(other))
            || newly_claimed.iter().any(|other| claim.conflicts(other))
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
            let remote = if folder_mode
                .folder
                .extension()
                .is_some_and(|ext| ext == "git")
            {
                folder_mode.folder.clone()
            } else {
                folder_mode.folder.join("vmux-vault.git")
            };
            if folder_mode.require_existing && !remote.exists() {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(
                        "selected folder does not contain a Vault".to_string(),
                    )));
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
        wake.notify();
    }
}

fn drain_folder_dialog(
    ops: Query<(
        Entity,
        &VaultWake,
        Has<ConnectCanceling>,
        Has<VaultOperationRequest<VaultChooseCloudFolderRequest>>,
        &FolderDialogTask,
    )>,
    dialogs: Query<(Option<&FolderPickResult>, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, wake, canceling, require_existing, dialog) in &ops {
        if canceling {
            commands.entity(dialog.0).try_despawn();
            commands.entity(entity).remove::<FolderDialogTask>();
            wake.notify();
            continue;
        }
        let Ok((result, state)) = dialogs.get(dialog.0) else {
            commands
                .entity(entity)
                .remove::<(FolderDialogTask, ConnectActive)>()
                .insert(VaultOperationOutcome(Err(String::new())));
            wake.notify();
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
        wake.notify();
    }
}
fn submit_folder_bare_check(
    ops: Query<
        (Entity, &ConnectFolderTarget, &VaultWake),
        (
            With<ConnectFolderCheckBare>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, remote, wake) in &ops {
        let task = GitProcessTask::spawn_global(
            wake,
            vec![
                "--git-dir".into(),
                remote.0.to_string_lossy().into_owned(),
                "rev-parse".into(),
                "--is-bare-repository".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_folder_bare_check(
    mut ops: Query<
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
) {
    for (entity, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectFolderCheckBare)>();
        if canceling {
            wake.notify();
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
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(
                        "selected folder is not a Vault repository".to_string(),
                    )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.notify();
    }
}

fn submit_folder_init_bare(
    ops: Query<
        (Entity, &ConnectFolderMode, &ConnectFolderTarget, &VaultWake),
        (
            With<ConnectFolderInitBare>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, mode, remote, wake) in &ops {
        let folder = mode.folder.clone();
        let remote_arg = remote.0.to_string_lossy().into_owned();
        let task = GitProcessTask(wake.spawn(move || {
            std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
            let output = std::process::Command::new("git")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args([
                    "-c",
                    "protocol.ext.allow=never",
                    "init",
                    "--bare",
                    "--",
                    &remote_arg,
                ])
                .output()
                .map_err(|error| format!("failed to run git: {error}"))?;
            Ok(ProcessOutcome::from_output(output))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_folder_init_bare(
    mut ops: Query<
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
) {
    for (entity, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectFolderInitBare)>();
        if canceling {
            wake.notify();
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
        wake.notify();
    }
}

fn submit_ensure_repo(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectEnsureRepo>,
            Without<FsUnitTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let task = wake.spawn(move || VaultRepositoryPath::at(&repository).ensure());
        commands.entity(entity).insert(FsUnitTask(task));
    }
}

fn drain_ensure_repo(
    mut ops: Query<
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
) {
    for (entity, is_create, init_only, wake, canceling, mut task) in &mut ops {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(FsUnitTask, ConnectEnsureRepo)>();
        if canceling {
            wake.notify();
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
        wake.notify();
    }
}

fn submit_resolve_url(
    ops: Query<
        (Entity, &ConnectRemoteMode, &VaultWake),
        (
            With<ConnectResolveUrl>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, mode, wake) in &ops {
        let repository = mode.0.trim();
        let lower = repository.to_ascii_lowercase();
        if repository.is_empty()
            || repository.starts_with('-')
            || lower.starts_with("ext::")
            || lower.starts_with("fd::")
        {
            commands
                .entity(entity)
                .remove::<(ConnectResolveUrl, ConnectActive, RepoClaim)>()
                .insert(VaultOperationOutcome(Err(
                    "invalid Vault repository specification".to_string(),
                )));
            wake.notify();
            continue;
        }
        if lower.starts_with("https://")
            || repository.starts_with("git@")
            || Path::new(repository).is_absolute()
        {
            commands
                .entity(entity)
                .remove::<ConnectResolveUrl>()
                .insert((
                    ConnectRemoteUrl(repository.to_string()),
                    ConnectReadPreviousOrigin,
                ));
            wake.notify();
            continue;
        }
        if repository.contains("://") {
            commands
                .entity(entity)
                .remove::<(ConnectResolveUrl, ConnectActive, RepoClaim)>()
                .insert(VaultOperationOutcome(Err(
                    "unsupported Vault repository URL scheme".to_string(),
                )));
            wake.notify();
            continue;
        }
        let task = GitProcessTask::spawn_gh(
            wake,
            None,
            vec![
                "repo".into(),
                "view".into(),
                "--json".into(),
                "url".into(),
                "--jq".into(),
                ".url".into(),
                "--".into(),
                repository.to_string(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_resolve_url(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectResolveUrl>,
    >,
    mut commands: Commands,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectResolveUrl)>();
        if canceling {
            wake.notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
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
        wake.notify();
    }
}
