use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::{
    ConnectActive, ConnectAfterInitGhCreate, ConnectAfterInitPush, ConnectCanceling,
    ConnectCheckCreateOrigin, ConnectCommitMessage, ConnectCreateMode, ConnectGhRepoCreate,
    ConnectGitAdd, ConnectGitCommit, ConnectGitStatus, ConnectInitOnly, ConnectKeyLoan,
    ConnectLocalBranch, ConnectPhase, ConnectPush, ConnectReadCurrentBranch,
    ConnectWriteLocalState, FailureRouter, OriginMutation,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use crate::storage::RepositoryVisibility;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_git_add,
                drain_git_add,
                submit_git_status,
                drain_git_status,
                submit_git_commit,
                drain_git_commit,
                submit_check_create_origin,
                drain_check_create_origin,
                submit_gh_repo_create,
                drain_gh_repo_create,
                submit_read_current_branch,
                drain_read_current_branch,
            )
                .chain()
                .in_set(ConnectPhase::Publish),
        );
    }
}

fn submit_git_add(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectGitAdd>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["add".into(), "--all".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_add(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectGitAdd>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectGitAdd)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectGitStatus);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_git_status(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectGitStatus>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["status".into(), "--porcelain".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_status(
    mut ops: Query<
        (
            Entity,
            Has<ConnectAfterInitGhCreate>,
            Has<ConnectAfterInitPush>,
            Has<ConnectInitOnly>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectGitStatus>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, gh_create, init_push, init_only, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectGitStatus)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let status = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
            .unwrap_or_default();
        if !status.is_empty() {
            commands.entity(entity).insert(ConnectGitCommit);
        } else if init_only {
            commands
                .entity(entity)
                .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan)>()
                .insert(VaultOperationOutcome(Ok(VaultOperationOutput::message(
                    String::new(),
                ))));
        } else if gh_create {
            commands.entity(entity).insert(ConnectCheckCreateOrigin);
        } else if init_push {
            commands.entity(entity).insert(ConnectReadCurrentBranch);
        } else {
            commands.entity(entity).insert(ConnectPush);
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_git_commit(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectCommitMessage, &VaultWake),
        (
            With<ConnectGitCommit>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, message, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "-c".into(),
                "commit.gpgSign=false".into(),
                "commit".into(),
                "-m".into(),
                message.0.clone(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_commit(
    mut ops: Query<
        (
            Entity,
            Has<ConnectAfterInitGhCreate>,
            Has<ConnectAfterInitPush>,
            Has<ConnectInitOnly>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectGitCommit>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, gh_create, init_push, init_only, has_origin, wake, canceling, mut task) in &mut ops
    {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectGitCommit)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) if init_only => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan)>()
                    .insert(VaultOperationOutcome(Ok(VaultOperationOutput::message(
                        String::new(),
                    ))));
            }
            Ok(_) if gh_create => {
                commands.entity(entity).insert(ConnectCheckCreateOrigin);
            }
            Ok(_) if init_push => {
                commands.entity(entity).insert(ConnectReadCurrentBranch);
            }
            Ok(_) => {
                commands.entity(entity).insert(ConnectPush);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_check_create_origin(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectCheckCreateOrigin>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["remote".into(), "get-url".into(), "origin".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_check_create_origin(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectCheckCreateOrigin>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectCheckCreateOrigin)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let origin = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
            .unwrap_or_default();
        if origin.is_empty() {
            commands.entity(entity).insert(ConnectGhRepoCreate);
        } else {
            commands
                .entity(entity)
                .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan)>()
                .insert(VaultOperationOutcome(Err(
                    "Vault already has an origin remote".to_string(),
                )));
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_gh_repo_create(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectCreateMode, &VaultWake),
        (
            With<ConnectGhRepoCreate>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, mode, wake) in &ops {
        let root_arg = storage.0.repository().to_string_lossy().into_owned();
        let visibility = match mode.visibility {
            RepositoryVisibility::Private => "--private",
            RepositoryVisibility::Public => "--public",
        };
        if mode.repository.trim().is_empty() || mode.repository.trim().starts_with('-') {
            commands
                .entity(entity)
                .remove::<(ConnectGhRepoCreate, ConnectActive, RepoClaim)>()
                .insert(VaultOperationOutcome(Err(
                    "invalid Vault repository name".to_string()
                )));
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let task = GitProcessTask::spawn_gh(
            wake,
            Some(storage.0.repository().to_path_buf()),
            vec![
                "repo".into(),
                "create".into(),
                visibility.into(),
                "--source".into(),
                root_arg,
                "--remote".into(),
                "origin".into(),
                "--push".into(),
                "--".into(),
                mode.repository.clone(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_gh_repo_create(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectGhRepoCreate>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectGhRepoCreate)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectWriteLocalState);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_read_current_branch(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectReadCurrentBranch>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["branch".into(), "--show-current".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_read_current_branch(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectReadCurrentBranch>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectReadCurrentBranch)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(branch) if !branch.is_empty() => {
                commands
                    .entity(entity)
                    .insert((ConnectLocalBranch(branch), ConnectPush));
            }
            Ok(_) => failures.fail(
                entity,
                has_origin,
                "Vault has no current branch".to_string(),
            ),
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
