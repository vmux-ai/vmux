use super::super::key::AcceptedStorage;
use super::{
    SyncCanceling, SyncCheckMergeBase, SyncDecodeRemote, SyncFetch, SyncKeyLoan,
    SyncListRemoteRefs, SyncPhase, SyncRemoteBranch, SyncResolveRemoteHead, SyncValidateLog,
    SyncValidateManifest, SyncVerifyRemoteRef,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use crate::storage::{
    INDEX_FILE, MANIFEST_FILE, OBJECTS_DIR, RECOVERY_DIR, RECOVERY_FILE, RemoteManifest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_fetch,
                drain_fetch,
                submit_remote_head,
                drain_remote_head,
                submit_verify_remote_ref,
                drain_verify_remote_ref,
                submit_list_remote_refs,
                drain_list_remote_refs,
                submit_validate_log,
                drain_validate_log,
                submit_validate_manifest,
                drain_validate_manifest,
            )
                .chain()
                .in_set(SyncPhase::Inspect),
        );
    }
}

fn submit_fetch(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncFetch>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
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
    mut ops: Query<(Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask), With<SyncFetch>>,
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_remote_head(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncResolveRemoteHead>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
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
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncResolveRemoteHead>,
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
            .remove::<(GitProcessTask, SyncResolveRemoteHead)>();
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
            .insert(SyncVerifyRemoteRef(candidates));
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_verify_remote_ref(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncVerifyRemoteRef, &VaultWake),
        (Without<GitProcessTask>, Without<SyncCanceling>),
    >,
    mut commands: Commands,
) {
    for (entity, storage, candidates, wake) in &ops {
        let Some(candidate) = candidates.0.first() else {
            commands
                .entity(entity)
                .remove::<SyncVerifyRemoteRef>()
                .insert(SyncListRemoteRefs);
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
                .remove::<SyncVerifyRemoteRef>()
                .insert((SyncRemoteBranch(checked), SyncValidateLog));
        } else if candidates.0.is_empty() {
            commands
                .entity(entity)
                .remove::<SyncVerifyRemoteRef>()
                .insert(SyncListRemoteRefs);
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_list_remote_refs(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncListRemoteRefs>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "for-each-ref".into(),
                "--format=%(refname:short)".into(),
                "refs/remotes/origin".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_list_remote_refs(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncListRemoteRefs>,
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
            .remove::<(GitProcessTask, SyncListRemoteRefs)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_validate_log(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncValidateLog>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "log".into(),
                remote.0.clone(),
                "--name-only".into(),
                "--pretty=format:".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_log(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncValidateLog>,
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
            .remove::<(GitProcessTask, SyncValidateLog)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(entries) => {
                let valid = entries
                    .lines()
                    .map(str::trim)
                    .all(|entry| entry.is_empty() || VaultRepoPath(entry).is_valid());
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

pub(crate) struct VaultRepoPath<'a>(pub(crate) &'a str);

impl VaultRepoPath<'_> {
    pub(crate) fn is_valid(&self) -> bool {
        let path = self.0;
        if path == MANIFEST_FILE || path == INDEX_FILE {
            return true;
        }
        if let Some(rest) = path
            .strip_prefix(RECOVERY_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
            && rest == RECOVERY_FILE
        {
            return true;
        }
        let Some(name) = path
            .strip_prefix(OBJECTS_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            return false;
        };
        name.len() == 64 && !name.contains('/')
    }
}

fn submit_validate_manifest(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncValidateManifest>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let spec = format!("{}:{MANIFEST_FILE}", remote.0);
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["show".into(), spec],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_manifest(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncValidateManifest>,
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
            .remove::<(GitProcessTask, SyncValidateManifest)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
