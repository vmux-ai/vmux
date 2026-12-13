use super::super::key::AcceptedStorage;
use super::{
    ConnectActive, ConnectCanceling, ConnectFetch, ConnectInstallOrigin, ConnectListRemoteRefs,
    ConnectPhase, ConnectReadPreviousOrigin, ConnectRemoteBranch, ConnectRemoteUrl,
    ConnectResolveRemoteHead, ConnectSetHead, ConnectValidateLog, ConnectVerifyRemoteRef,
    FailureRouter, OriginMutation,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct TransportPlugin;

impl Plugin for TransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_read_previous_origin,
                drain_read_previous_origin,
                submit_install_origin,
                drain_install_origin,
                submit_fetch,
                drain_fetch,
                submit_set_head,
                drain_set_head,
                submit_remote_head,
                drain_remote_head,
                submit_verify_remote_ref,
                drain_verify_remote_ref,
            )
                .chain()
                .in_set(ConnectPhase::Transport),
        );
    }
}

fn submit_read_previous_origin(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectReadPreviousOrigin>,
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

fn drain_read_previous_origin(
    mut ops: Query<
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_install_origin(
    ops: Query<
        (Entity, &AcceptedStorage, &OriginMutation, &VaultWake),
        (
            With<ConnectInstallOrigin>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, mutation, wake) in &ops {
        let subcommand = if mutation.previous.is_some() {
            "set-url"
        } else {
            "add"
        };
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "-c".into(),
                "protocol.ext.allow=never".into(),
                "remote".into(),
                subcommand.into(),
                "--".into(),
                "origin".into(),
                mutation.installed.clone(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_install_origin(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectInstallOrigin>,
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
            .remove::<(GitProcessTask, ConnectInstallOrigin)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_fetch(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectFetch>,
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
            vec!["fetch".into(), "origin".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_fetch(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectFetch>,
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
            .remove::<(GitProcessTask, ConnectFetch)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectSetHead);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_set_head(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectSetHead>,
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
            vec![
                "remote".into(),
                "set-head".into(),
                "origin".into(),
                "--auto".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_set_head(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectSetHead>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        if TaskPoll(job_wake.as_deref()).poll(&mut task.0).is_none() {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectSetHead)>();
        if !canceling {
            commands.entity(entity).insert(ConnectResolveRemoteHead);
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_remote_head(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectResolveRemoteHead>,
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
            vec![
                "symbolic-ref".into(),
                "--short".into(),
                "refs/remotes/origin/HEAD".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_remote_head(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectResolveRemoteHead>,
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
            .remove::<(GitProcessTask, ConnectResolveRemoteHead)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_verify_remote_ref(
    ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &ConnectVerifyRemoteRef,
            &VaultWake,
        ),
        (Without<GitProcessTask>, Without<ConnectCanceling>),
    >,
    mut commands: Commands,
) {
    for (entity, storage, candidates, wake) in &ops {
        let Some(candidate) = candidates.0.first() else {
            commands
                .entity(entity)
                .remove::<ConnectVerifyRemoteRef>()
                .insert(ConnectListRemoteRefs);
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        };
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["rev-parse".into(), "--verify".into(), candidate.clone()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_verify_remote_ref(
    mut ops: Query<(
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
