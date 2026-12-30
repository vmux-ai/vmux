use super::super::key::{
    AcceptedStorage, EcsKeyCall, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::super::process::{
    GitProcessTask, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    BaselineReadTask, ManifestReadTask, PushAttempt, RecoveryCheckTask, SyncAcquireKey,
    SyncBaseline, SyncBranch, SyncCanceling, SyncCheckBranch, SyncCheckOrigin, SyncCheckRepo,
    SyncFetch, SyncGitTask, SyncKeyError, SyncKeyLoan, SyncKeyPending, SyncLoadBaseline,
    SyncManifest, SyncPhase,
};
use crate::storage::{
    LocalEntry, RecoveryEnvelope, RemoteManifest, VaultGitExec, VaultLocalState,
    VaultRepositoryPath,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::task::Waker;
use vmux_ecs::{JobWake, OperationBundle, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct PreflightPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Repo,
    Branch,
    Key,
    Baseline,
}

impl Plugin for PreflightPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Repo, Step::Branch, Step::Key, Step::Baseline)
                .chain()
                .in_set(SyncPhase::Preflight),
        )
        .add_systems(
            Update,
            (
                (
                    submit_check_repo,
                    drain_check_repo,
                    submit_check_origin,
                    drain_check_origin,
                )
                    .chain()
                    .in_set(Step::Repo),
                (submit_check_branch, drain_check_branch)
                    .chain()
                    .in_set(Step::Branch),
                (submit_key_load, drain_key_load, drain_recovery_check)
                    .chain()
                    .in_set(Step::Key),
                (submit_baseline, drain_baseline)
                    .chain()
                    .in_set(Step::Baseline),
            ),
        );
    }
}

fn submit_check_repo(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncCheckRepo>,
            Without<ManifestReadTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let repository = storage.0.repository.clone();
        let task = ManifestReadTask::from((wake, job_wake.as_deref(), move || {
            if !repository.join(".git").is_dir() {
                return Err("Vault is not connected to Git".to_string());
            }
            RemoteManifest::try_from(&VaultRepositoryPath::from(repository.as_path()))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_check_repo(
    mut ops: Populated<(
        Entity,
        &VaultWake,
        Has<SyncCanceling>,
        &mut ManifestReadTask,
    )>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(ManifestReadTask, SyncCheckRepo)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(manifest) => {
                commands
                    .entity(entity)
                    .insert((SyncManifest(manifest), SyncCheckOrigin));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<RepoClaim>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_check_origin(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncCheckOrigin>,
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
                dir: Some(storage.0.repository.clone()),
                args: vec!["remote".into(), "get-url".into(), "origin".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_check_origin(
    mut ops: Populated<SyncGitTask, With<SyncCheckOrigin>>,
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
            .remove::<(GitProcessTask, SyncCheckOrigin)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let origin = result
            .ok()
            .and_then(|outcome| String::try_from(outcome).ok())
            .unwrap_or_default();
        if origin.is_empty() {
            commands
                .entity(entity)
                .remove::<RepoClaim>()
                .insert(VaultOperationOutcome(Err(
                    "Vault has no origin remote".to_string()
                )));
        } else {
            commands.entity(entity).insert(SyncCheckBranch);
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_check_branch(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncCheckBranch>,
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
                dir: Some(storage.0.repository.clone()),
                args: vec!["branch".into(), "--show-current".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_check_branch(
    mut ops: Populated<SyncGitTask, With<SyncCheckBranch>>,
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
            .remove::<(GitProcessTask, SyncCheckBranch)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let branch = result.and_then(String::try_from);
        match branch {
            Ok(branch) if !branch.is_empty() => {
                commands
                    .entity(entity)
                    .insert((SyncBranch(branch), SyncAcquireKey));
            }
            Ok(_) => {
                commands
                    .entity(entity)
                    .remove::<RepoClaim>()
                    .insert(VaultOperationOutcome(Err(
                        "Vault has no current branch".to_string()
                    )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<RepoClaim>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_key_load(
    ops: Populated<
        (Entity, &KeyPort, &SyncManifest, &VaultWake),
        (
            With<SyncAcquireKey>,
            Without<SyncKeyPending>,
            Without<RecoveryCheckTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, port, manifest, wake) in &ops {
        let request = commands
            .spawn((
                OperationBundle::named("vault.key.load").running(),
                OperationRetained,
                KeyRequester(port.origin),
                VaultId(manifest.0.vault_id.clone()),
                LoadKey,
                EcsKeyCall,
            ))
            .id();
        commands.entity(entity).insert(SyncKeyPending(request));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_key_load(
    ops: Populated<
        (
            Entity,
            &AcceptedStorage,
            &SyncKeyPending,
            &VaultWake,
            Has<SyncCanceling>,
        ),
        With<SyncAcquireKey>,
    >,
    outcomes: Query<&KeyOutcome>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, request, wake, canceling) in &ops {
        let Ok(outcome) = outcomes.get(request.0) else {
            continue;
        };
        commands.entity(request.0).despawn();
        commands.entity(entity).remove::<SyncKeyPending>();
        if canceling {
            commands.entity(entity).remove::<SyncAcquireKey>();
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match &outcome.result {
            Ok(key) => {
                commands.entity(entity).remove::<SyncAcquireKey>().insert((
                    SyncKeyLoan {
                        key: Zeroizing::new(key.to_vec()),
                        owner: outcome.owner,
                        generation: outcome.generation,
                    },
                    SyncLoadBaseline,
                ));
            }
            Err(error) => {
                let repository = storage.0.repository.clone();
                let task = RecoveryCheckTask::from((wake, job_wake.as_deref(), move || {
                    Option::<RecoveryEnvelope>::try_from(&VaultRepositoryPath::from(
                        repository.as_path(),
                    ))
                    .is_ok_and(|envelope| envelope.is_some())
                }));
                commands
                    .entity(entity)
                    .insert((SyncKeyError(error.clone()), task));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_recovery_check(
    mut ops: Populated<
        (
            Entity,
            &SyncKeyError,
            &VaultWake,
            Has<SyncCanceling>,
            &mut RecoveryCheckTask,
        ),
        With<SyncAcquireKey>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, error, wake, canceling, mut task) in &mut ops {
        let Some(has_recovery) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(RecoveryCheckTask, SyncKeyError, SyncAcquireKey)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let message = if !has_recovery {
            "This Vault is locked on this device. No recovery method is registered. Open it on a device that can already unlock it, then add a Recovery Key."
                .to_string()
        } else {
            error.0.clone()
        };
        commands
            .entity(entity)
            .remove::<RepoClaim>()
            .insert(VaultOperationOutcome(Err(message)));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_baseline(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncKeyLoan, &VaultWake),
        (
            With<SyncLoadBaseline>,
            Without<BaselineReadTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository.clone();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = BaselineReadTask::from((wake, job_wake.as_deref(), move || {
            let files = BTreeMap::<String, LocalEntry>::try_from(VaultLocalState(&repository))
                .unwrap_or_else(|_| {
                    let mut files = BTreeMap::new();
                    let _ = RemoteManifest::try_from((
                        &VaultRepositoryPath::from(repository.as_path()),
                        key.as_slice(),
                        &mut files,
                    ));
                    files
                });
            Ok(files)
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_baseline(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut BaselineReadTask,
        ),
        With<SyncLoadBaseline>,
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
            .remove::<(BaselineReadTask, SyncLoadBaseline)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(baseline) => {
                commands
                    .entity(entity)
                    .insert((SyncBaseline(baseline), PushAttempt(0), SyncFetch));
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
