use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    ConnectActive, ConnectCanceling, ConnectFetch, ConnectGitTask, ConnectInstallOrigin,
    ConnectListRemoteRefs, ConnectPhase, ConnectReadPreviousOrigin, ConnectRemoteBranch,
    ConnectRemoteUrl, ConnectResolveRemoteHead, ConnectSetHead, ConnectValidateLog,
    ConnectVerifyRemoteRef, FailConnect, OriginMutation,
};
use crate::storage::VaultGitExec;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct TransportPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Origin,
    Fetch,
    RemoteHead,
}

impl Plugin for TransportPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Origin, Step::Fetch, Step::RemoteHead)
                .chain()
                .in_set(ConnectPhase::Transport),
        )
        .add_systems(
            Update,
            (
                (
                    submit_read_previous_origin,
                    drain_read_previous_origin,
                    submit_install_origin,
                    drain_install_origin,
                )
                    .chain()
                    .in_set(Step::Origin),
                (submit_fetch, drain_fetch, submit_set_head, drain_set_head)
                    .chain()
                    .in_set(Step::Fetch),
                (
                    submit_remote_head,
                    drain_remote_head,
                    submit_verify_remote_ref,
                    drain_verify_remote_ref,
                )
                    .chain()
                    .in_set(Step::RemoteHead),
            ),
        );
    }
}

fn submit_read_previous_origin(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectReadPreviousOrigin>,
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

fn drain_read_previous_origin(
    mut ops: Populated<
        (
            Entity,
            &ConnectRemoteUrl,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectReadPreviousOrigin>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, url, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectReadPreviousOrigin)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let previous = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
            .filter(|value| !value.is_empty());
        commands.entity(entity).insert((
            OriginMutation {
                previous,
                installed: url.0.clone(),
            },
            ConnectInstallOrigin,
        ));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_install_origin(
    ops: Populated<
        (Entity, &AcceptedStorage, &OriginMutation, &VaultWake),
        (
            With<ConnectInstallOrigin>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, mutation, wake) in &ops {
        let subcommand = if mutation.previous.is_some() {
            "set-url"
        } else {
            "add"
        };
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "-c".into(),
                    "protocol.ext.allow=never".into(),
                    "remote".into(),
                    subcommand.into(),
                    "--".into(),
                    "origin".into(),
                    mutation.installed.clone(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_install_origin(
    mut ops: Populated<ConnectGitTask, With<ConnectInstallOrigin>>,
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
            .remove::<(GitProcessTask, ConnectInstallOrigin)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectFetch);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, OriginMutation)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_fetch(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectFetch>,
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
                args: vec!["fetch".into(), "origin".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_fetch(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectFetch>>,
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
            .remove::<(GitProcessTask, ConnectFetch)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectSetHead);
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

fn submit_set_head(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectSetHead>,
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
                args: vec![
                    "remote".into(),
                    "set-head".into(),
                    "origin".into(),
                    "--auto".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_set_head(
    mut ops: Populated<ConnectGitTask, With<ConnectSetHead>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        if TaskPoll(job_wake.as_deref()).poll(&mut task.0).is_none() {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectSetHead)>();
        if !canceling {
            commands.entity(entity).insert(ConnectResolveRemoteHead);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_remote_head(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectResolveRemoteHead>,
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
                args: vec![
                    "symbolic-ref".into(),
                    "--short".into(),
                    "refs/remotes/origin/HEAD".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_remote_head(
    mut ops: Populated<ConnectGitTask, With<ConnectResolveRemoteHead>>,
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
            .remove::<(GitProcessTask, ConnectResolveRemoteHead)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let mut candidates = Vec::new();
        if let Ok(outcome) = result
            && let Ok(symbolic) = outcome.text()
            && symbolic.starts_with("origin/")
        {
            candidates.push(symbolic);
        }
        for fallback in ["origin/main", "origin/master"] {
            if !candidates.iter().any(|c| c == fallback) {
                candidates.push(fallback.to_string());
            }
        }
        commands
            .entity(entity)
            .insert(ConnectVerifyRemoteRef(candidates));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_verify_remote_ref(
    ops: Populated<
        (
            Entity,
            &AcceptedStorage,
            &ConnectVerifyRemoteRef,
            &VaultWake,
        ),
        (Without<GitProcessTask>, Without<ConnectCanceling>),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, candidates, wake) in &ops {
        let Some(candidate) = candidates.0.first() else {
            commands
                .entity(entity)
                .remove::<ConnectVerifyRemoteRef>()
                .insert(ConnectListRemoteRefs);
            wake.0
                .as_ref()
                .or(job_wake.as_deref().map(|w| &w.0))
                .unwrap_or(Waker::noop())
                .wake_by_ref();
            continue;
        };
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["rev-parse".into(), "--verify".into(), candidate.clone()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_verify_remote_ref(
    mut ops: Populated<(
        Entity,
        &mut ConnectVerifyRemoteRef,
        &VaultWake,
        Has<ConnectCanceling>,
        &mut GitProcessTask,
    )>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, mut candidates, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<GitProcessTask>();
        if canceling {
            commands.entity(entity).remove::<ConnectVerifyRemoteRef>();
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let checked = if candidates.0.is_empty() {
            String::new()
        } else {
            candidates.0.remove(0)
        };
        if result.is_ok_and(|outcome| outcome.success) && !checked.is_empty() {
            commands
                .entity(entity)
                .remove::<ConnectVerifyRemoteRef>()
                .insert((ConnectRemoteBranch(checked), ConnectValidateLog));
        } else if candidates.0.is_empty() {
            commands
                .entity(entity)
                .remove::<ConnectVerifyRemoteRef>()
                .insert(ConnectListRemoteRefs);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
