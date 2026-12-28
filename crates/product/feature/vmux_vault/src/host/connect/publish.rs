use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    ConnectActive, ConnectAfterInitGhCreate, ConnectAfterInitPush, ConnectCanceling,
    ConnectCheckCreateOrigin, ConnectCommitMessage, ConnectCreateMode, ConnectGhRepoCreate,
    ConnectGitAdd, ConnectGitCommit, ConnectGitStatus, ConnectGitTask, ConnectInitOnly,
    ConnectKeyLoan, ConnectLocalBranch, ConnectPhase, ConnectPush, ConnectReadCurrentBranch,
    ConnectWriteLocalState, FailConnect, OriginMutation,
};
use crate::storage::{RepositoryVisibility, VaultGhExec, VaultGitExec};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct PublishPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Stage,
    Commit,
    Remote,
}

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Stage, Step::Commit, Step::Remote)
                .chain()
                .in_set(ConnectPhase::Publish),
        )
        .add_systems(
            Update,
            (
                (
                    submit_git_add,
                    drain_git_add,
                    submit_git_status,
                    drain_git_status,
                )
                    .chain()
                    .in_set(Step::Stage),
                (
                    submit_git_commit,
                    drain_git_commit,
                    submit_check_create_origin,
                    drain_check_create_origin,
                )
                    .chain()
                    .in_set(Step::Commit),
                (
                    submit_gh_repo_create,
                    drain_gh_repo_create,
                    submit_read_current_branch,
                    drain_read_current_branch,
                )
                    .chain()
                    .in_set(Step::Remote),
            ),
        );
    }
}

fn submit_git_add(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectGitAdd>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["add".into(), "--all".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_git_add(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectGitAdd>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (mut op, has_origin) in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectGitAdd)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectGitStatus);
            }
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_git_status(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectGitStatus>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["status".into(), "--porcelain".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_git_status(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_git_commit(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectCommitMessage, &VaultWake),
        (
            With<ConnectGitCommit>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, message, wake) in &ops {
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "-c".into(),
                    "commit.gpgSign=false".into(),
                    "commit".into(),
                    "-m".into(),
                    message.0.clone(),
                ],
            },
        ));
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_check_create_origin(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectCheckCreateOrigin>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["remote".into(), "get-url".into(), "origin".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_check_create_origin(
    mut ops: Populated<ConnectGitTask, With<ConnectCheckCreateOrigin>>,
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
            .remove::<(GitProcessTask, ConnectCheckCreateOrigin)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_gh_repo_create(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectCreateMode, &VaultWake),
        (
            With<ConnectGhRepoCreate>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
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
            wake.0
                .as_ref()
                .or(job_wake.as_deref().map(|w| &w.0))
                .unwrap_or(Waker::noop())
                .wake_by_ref();
            continue;
        }
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGhExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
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
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_gh_repo_create(
    mut ops: Populated<ConnectGitTask, With<ConnectGhRepoCreate>>,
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
            .remove::<(GitProcessTask, ConnectGhRepoCreate)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_read_current_branch(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectReadCurrentBranch>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["branch".into(), "--show-current".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_read_current_branch(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectReadCurrentBranch>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (mut op, has_origin) in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectReadCurrentBranch)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(branch) if !branch.is_empty() => {
                commands
                    .entity(entity)
                    .insert((ConnectLocalBranch(branch), ConnectPush));
            }
            Ok(_) => commands.queue(FailConnect {
                entity,
                has_origin,
                error: "Vault has no current branch".to_string(),
            }),
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
