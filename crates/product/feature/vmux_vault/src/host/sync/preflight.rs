use super::super::key::{
    AcceptedStorage, EcsKeyRequest, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::{
    BaselineReadTask, ManifestReadTask, PushAttempt, RecoveryCheckTask, SyncAcquireKey,
    SyncBaseline, SyncBranch, SyncCanceling, SyncCheckBranch, SyncCheckOrigin, SyncCheckRepo,
    SyncFetch, SyncKeyError, SyncKeyLoan, SyncKeyRequest, SyncLoadBaseline, SyncManifest,
    SyncPhase,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use crate::storage::{VaultLocalState, VaultRepositoryPath};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct PreflightPlugin;

impl Plugin for PreflightPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_check_repo,
                drain_check_repo,
                submit_check_origin,
                drain_check_origin,
                submit_check_branch,
                drain_check_branch,
                submit_key_load,
                drain_key_load,
                drain_recovery_check,
                submit_baseline,
                drain_baseline,
            )
                .chain()
                .in_set(SyncPhase::Preflight),
        );
    }
}

fn submit_check_repo(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncCheckRepo>,
            Without<ManifestReadTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
            if !repository.join(".git").is_dir() {
                return Err("Vault is not connected to Git".to_string());
            }
            VaultRepositoryPath::at(&repository).manifest()
        });
        commands.entity(entity).insert(ManifestReadTask(task));
    }
}

fn drain_check_repo(
    mut ops: Query<(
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_check_origin(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncCheckOrigin>,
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
            vec!["remote".into(), "get-url".into(), "origin".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_check_origin(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncCheckOrigin>,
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
            .remove::<(GitProcessTask, SyncCheckOrigin)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let origin = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_check_branch(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncCheckBranch>,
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
            vec!["branch".into(), "--show-current".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_check_branch(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncCheckBranch>,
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
            .remove::<(GitProcessTask, SyncCheckBranch)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let branch = result.and_then(ProcessOutcome::text);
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_key_load(
    ops: Query<
        (Entity, &KeyPort, &SyncManifest, &VaultWake),
        (
            With<SyncAcquireKey>,
            Without<SyncKeyRequest>,
            Without<RecoveryCheckTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, port, manifest, wake) in &ops {
        let request = commands
            .spawn((
                Operation::bundle("vault.key.load").unwrap().running(),
                OperationRetained,
                KeyRequester(port.origin),
                VaultId(manifest.0.vault_id.clone()),
                LoadKey,
                EcsKeyRequest,
            ))
            .id();
        commands.entity(entity).insert(SyncKeyRequest(request));
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_key_load(
    ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &SyncKeyRequest,
            &VaultWake,
            Has<SyncCanceling>,
        ),
        With<SyncAcquireKey>,
    >,
    outcomes: Query<&KeyOutcome>,
    mut commands: Commands,
) {
    for (entity, storage, request, wake, canceling) in &ops {
        let Ok(outcome) = outcomes.get(request.0) else {
            continue;
        };
        commands.entity(request.0).despawn();
        commands.entity(entity).remove::<SyncKeyRequest>();
        if canceling {
            commands.entity(entity).remove::<SyncAcquireKey>();
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
                let repository = storage.0.repository().to_path_buf();
                let task = RecoveryCheckTask::spawn(wake, repository);
                commands
                    .entity(entity)
                    .insert((SyncKeyError(error.clone()), task));
            }
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_recovery_check(
    mut ops: Query<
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_baseline(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncKeyLoan, &VaultWake),
        (
            With<SyncLoadBaseline>,
            Without<BaselineReadTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
            let files = VaultLocalState::baseline(&repository).unwrap_or_else(|_| {
                VaultRepositoryPath::at(&repository)
                    .load_encrypted_snapshot(&key)
                    .map(|(_, files)| files)
                    .unwrap_or_default()
            });
            Ok(files)
        });
        commands.entity(entity).insert(BaselineReadTask(task));
    }
}

fn drain_baseline(
    mut ops: Query<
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
