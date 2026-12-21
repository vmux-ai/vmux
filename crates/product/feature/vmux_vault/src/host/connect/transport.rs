use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, GitProcesses, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultTasks,
    VaultWake,
};
use super::{
    ConnectActive, ConnectCanceling, ConnectFetch, ConnectInstallOrigin, ConnectListRemoteRefs,
    ConnectPhase, ConnectReadPreviousOrigin, ConnectRemoteBranch, ConnectRemoteUrl,
    ConnectResolveRemoteHead, ConnectSetHead, ConnectValidateLog, ConnectVerifyRemoteRef,
    FailureRouter, OriginMutation,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, url, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectReadPreviousOrigin)>();
        if canceling {
            tasks.notify(wake);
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
        tasks.notify(wake);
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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, mutation, wake) in &ops {
        let subcommand = if mutation.previous.is_some() {
            "set-url"
        } else {
            "add"
        };
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectInstallOrigin)>();
        if canceling {
            tasks.notify(wake);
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
        tasks.notify(wake);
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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectFetch)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectSetHead);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        tasks.notify(wake);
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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        if tasks.poll(&mut task.0).is_none() {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectSetHead)>();
        if !canceling {
            commands.entity(entity).insert(ConnectResolveRemoteHead);
        }
        tasks.notify(wake);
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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectResolveRemoteHead)>();
        if canceling {
            tasks.notify(wake);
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
        tasks.notify(wake);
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
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, candidates, wake) in &ops {
        let Some(candidate) = candidates.0.first() else {
            commands
                .entity(entity)
                .remove::<ConnectVerifyRemoteRef>()
                .insert(ConnectListRemoteRefs);
            git.tasks.notify(wake);
            continue;
        };
        let task = git.spawn(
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
    tasks: VaultTasks,
) {
    for (entity, mut candidates, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<GitProcessTask>();
        if canceling {
            commands.entity(entity).remove::<ConnectVerifyRemoteRef>();
            tasks.notify(wake);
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
        tasks.notify(wake);
    }
}
