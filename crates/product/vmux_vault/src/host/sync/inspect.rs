use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    SyncCanceling, SyncCheckMergeBase, SyncDecodeRemote, SyncFetch, SyncGitTask, SyncKeyLoan,
    SyncListRemoteRefs, SyncPhase, SyncRemoteBranch, SyncResolveRemoteHead, SyncValidateLog,
    SyncValidateManifest, SyncVerifyRemoteRef,
};
use crate::storage::{
    INDEX_FILE, MANIFEST_FILE, OBJECTS_DIR, RECOVERY_DIR, RECOVERY_FILE, RemoteManifest,
    VaultGitExec,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct InspectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Fetch,
    Refs,
    Validate,
}

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Fetch, Step::Refs, Step::Validate)
                .chain()
                .in_set(SyncPhase::Inspect),
        )
        .add_systems(
            Update,
            (
                (
                    submit_fetch,
                    drain_fetch,
                    submit_remote_head,
                    drain_remote_head,
                )
                    .chain()
                    .in_set(Step::Fetch),
                (
                    submit_verify_remote_ref,
                    drain_verify_remote_ref,
                    submit_list_remote_refs,
                    drain_list_remote_refs,
                )
                    .chain()
                    .in_set(Step::Refs),
                (
                    submit_validate_log,
                    drain_validate_log,
                    submit_validate_manifest,
                    drain_validate_manifest,
                )
                    .chain()
                    .in_set(Step::Validate),
            ),
        );
    }
}

fn submit_fetch(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncFetch>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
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
    mut ops: Populated<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncFetch>,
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
            .remove::<(GitProcessTask, SyncFetch)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands
                    .entity(entity)
                    .remove::<SyncRemoteBranch>()
                    .insert(SyncResolveRemoteHead);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_remote_head(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncResolveRemoteHead>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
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
    mut ops: Populated<SyncGitTask, With<SyncResolveRemoteHead>>,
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
            .remove::<(GitProcessTask, SyncResolveRemoteHead)>();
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
            .insert(SyncVerifyRemoteRef(candidates));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_verify_remote_ref(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncVerifyRemoteRef, &VaultWake),
        (Without<GitProcessTask>, Without<SyncCanceling>),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, candidates, wake) in &ops {
        let Some(candidate) = candidates.0.first() else {
            commands
                .entity(entity)
                .remove::<SyncVerifyRemoteRef>()
                .insert(SyncListRemoteRefs);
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
        &mut SyncVerifyRemoteRef,
        &VaultWake,
        Has<SyncCanceling>,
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
            commands.entity(entity).remove::<SyncVerifyRemoteRef>();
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
                .remove::<SyncVerifyRemoteRef>()
                .insert((SyncRemoteBranch(checked), SyncValidateLog));
        } else if candidates.0.is_empty() {
            commands
                .entity(entity)
                .remove::<SyncVerifyRemoteRef>()
                .insert(SyncListRemoteRefs);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_list_remote_refs(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncListRemoteRefs>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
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
                    "for-each-ref".into(),
                    "--format=%(refname:short)".into(),
                    "refs/remotes/origin".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_list_remote_refs(
    mut ops: Populated<SyncGitTask, With<SyncListRemoteRefs>>,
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
            .remove::<(GitProcessTask, SyncListRemoteRefs)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let branches: Vec<String> = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
            .unwrap_or_default()
            .lines()
            .filter(|branch| *branch != "origin/HEAD" && !branch.is_empty())
            .map(str::to_string)
            .collect();
        if branches.len() == 1 {
            commands
                .entity(entity)
                .insert((SyncRemoteBranch(branches[0].clone()), SyncValidateLog));
        } else {
            commands.entity(entity).insert(SyncDecodeRemote);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_validate_log(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncValidateLog>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "log".into(),
                    remote.0.clone(),
                    "--name-only".into(),
                    "--pretty=format:".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_log(
    mut ops: Populated<SyncGitTask, With<SyncValidateLog>>,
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
            .remove::<(GitProcessTask, SyncValidateLog)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(entries) => {
                let valid = entries
                    .lines()
                    .map(str::trim)
                    .all(|entry| entry.is_empty() || VaultRepoPath::try_from(entry).is_ok());
                if valid {
                    commands.entity(entity).insert(SyncValidateManifest);
                } else {
                    commands
                        .entity(entity)
                        .remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(
                            "selected repository contains plaintext or non-Vault history"
                                .to_string(),
                        )));
                }
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

pub(crate) struct VaultRepoPath;

impl TryFrom<&str> for VaultRepoPath {
    type Error = ();

    fn try_from(path: &str) -> Result<Self, Self::Error> {
        if path == MANIFEST_FILE || path == INDEX_FILE {
            return Ok(Self);
        }
        if let Some(rest) = path
            .strip_prefix(RECOVERY_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
            && rest == RECOVERY_FILE
        {
            return Ok(Self);
        }
        let Some(name) = path
            .strip_prefix(OBJECTS_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            return Err(());
        };
        if name.len() == 64 && !name.contains('/') {
            Ok(Self)
        } else {
            Err(())
        }
    }
}

fn submit_validate_manifest(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncValidateManifest>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let spec = format!("{}:{MANIFEST_FILE}", remote.0);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["show".into(), spec],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_manifest(
    mut ops: Populated<SyncGitTask, With<SyncValidateManifest>>,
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
            .remove::<(GitProcessTask, SyncValidateManifest)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let manifest = result
            .and_then(ProcessOutcome::text)
            .and_then(|source| RemoteManifest::try_from(source.as_bytes()));
        match manifest {
            Ok(_) => {
                commands.entity(entity).insert(SyncCheckMergeBase);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
