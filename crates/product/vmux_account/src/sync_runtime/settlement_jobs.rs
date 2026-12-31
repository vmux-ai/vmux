use std::marker::PhantomData;
use std::path::PathBuf;
#[cfg(test)]
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::record::{Receipt, Record};
use vmux_ecs::{Operation, OperationState, WakeOnAddPlugin};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};
#[cfg(test)]
use vmux_test::Driver;

use super::TaskOwner;
use super::store::{PendingRecord, SyncDb, SyncTx};
use crate::sync::{Checkpoint, Origin};

pub(super) struct SettlementJobsPlugin;

impl bevy_app::Plugin for SettlementJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<AcknowledgeOutcome>::default(),
            WorkerTaskPlugin::<SaveConflictOutcome>::default(),
            WakeOnAddPlugin::<PendingAcknowledge>::default(),
            WakeOnAddPlugin::<PendingSaveConflict>::default(),
        ))
        .add_systems(
            Update,
            (submit_acknowledge, submit_save_conflict).in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(super) struct Acknowledge {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) receipt: Receipt,
}

#[derive(Component)]
pub(super) struct PendingAcknowledge;

#[derive(Component)]
pub(super) struct AcknowledgeOutcome(pub(super) Option<Result<Checkpoint, String>>);

#[derive(Component, Clone)]
pub(super) struct SaveConflict {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) operation: Uuid,
    pub(super) current: Option<Record>,
}

#[derive(Component)]
pub(super) struct PendingSaveConflict;

#[derive(Component)]
pub(super) struct SaveConflictOutcome(pub(super) Option<Result<(), String>>);

fn submit_acknowledge(
    pending: Populated<
        (Entity, &Acknowledge, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            With<PendingAcknowledge>,
            Without<WorkerTaskRunning<AcknowledgeOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingAcknowledge>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> Result<Checkpoint, String> {
                    let mut db = SyncDb::try_from(
                        Connection::open(job.data.join("accounts.sqlite"))
                            .map_err(|error| error.to_string())?,
                    )?;
                    let transaction =
                        db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                            .map_err(|error| error.to_string())?;
                    let pending = PendingRecord::try_from((
                        SyncTx(&transaction),
                        &job.origin,
                        job.receipt.operation_id,
                    ))?
                    .0
                    .ok_or("outbound operation disappeared")?;
                    if pending.profile_id != job.receipt.entity_id
                        || pending
                            .base_revision
                            .and_then(|revision| revision.checked_add(1))
                            != Some(job.receipt.revision)
                    {
                        return Err("receipt does not match the sealed operation".into());
                    }
                    transaction
                        .execute(
                            SyncTx::CHECKPOINT_SQL,
                            params![
                                pending.profile_id.to_string(),
                                job.origin.server,
                                job.origin.account.to_string(),
                                job.receipt.revision,
                                pending.local_revision,
                                pending.name.is_none()
                            ],
                        )
                        .map_err(|error| error.to_string())?;
                    transaction
                    .execute(
                        "delete from profile_outbox where id=?1 and server=?2 and account_id=?3",
                        params![
                            pending.operation_id.to_string(),
                            job.origin.server,
                            job.origin.account.to_string()
                        ],
                    )
                    .map_err(|error| error.to_string())?;
                    let checkpoint = transaction
                        .query_row(
                            SyncTx::STATE_SQL,
                            params![
                                pending.profile_id.to_string(),
                                job.origin.server,
                                job.origin.account.to_string()
                            ],
                            |row| {
                                Ok(Checkpoint {
                                    profile_id: pending.profile_id,
                                    remote_revision: row.get(0)?,
                                    local_revision: row.get(1)?,
                                    deleted: row.get(2)?,
                                })
                            },
                        )
                        .optional()
                        .map_err(|error| error.to_string())?
                        .ok_or("Profile checkpoint disappeared")?;
                    transaction.commit().map_err(|error| error.to_string())?;
                    Ok(checkpoint)
                })();
                AcknowledgeOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingAcknowledge>()
                .try_insert((
                    OperationState::Running,
                    TaskOwner::<AcknowledgeOutcome>(parent.map(ChildOf::parent), PhantomData),
                ));
        }
    }
}

fn submit_save_conflict(
    pending: Populated<
        (Entity, &SaveConflict, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            With<PendingSaveConflict>,
            Without<WorkerTaskRunning<SaveConflictOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingSaveConflict>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> Result<(), String> {
                    let mut db = SyncDb::try_from(
                        Connection::open(job.data.join("accounts.sqlite"))
                            .map_err(|error| error.to_string())?,
                    )?;
                    let transaction =
                        db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                            .map_err(|error| error.to_string())?;
                    let mut pending = PendingRecord::try_from((
                        SyncTx(&transaction),
                        &job.origin,
                        job.operation,
                    ))?
                    .0
                    .ok_or("outbound operation disappeared")?;
                    pending.conflict = job.current;
                    pending.conflicted = true;
                    let value =
                        serde_json::to_string(&pending).map_err(|error| error.to_string())?;
                    transaction
                        .execute(
                            "update profile_outbox set value=?2 where id=?1",
                            params![pending.operation_id.to_string(), value],
                        )
                        .map_err(|error| error.to_string())?;
                    transaction.commit().map_err(|error| error.to_string())
                })();
                SaveConflictOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSaveConflict>()
                .try_insert((
                    OperationState::Running,
                    TaskOwner::<SaveConflictOutcome>(parent.map(ChildOf::parent), PhantomData),
                ));
        }
    }
}

#[cfg(test)]
pub(super) fn run_acknowledge_for_test(request: Acknowledge) -> Result<Checkpoint, String> {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        WorkerTaskPlugin::<AcknowledgeOutcome>::default(),
    ))
    .add_systems(Update, submit_acknowledge.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("account.profile-transfer").unwrap(),
            request,
            PendingAcknowledge,
        ))
        .id();
    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<AcknowledgeOutcome>(entity).is_some()
        })
        .expect("acknowledge timed out");
    app.world_mut()
        .get_mut::<AcknowledgeOutcome>(entity)
        .unwrap()
        .0
        .take()
        .unwrap()
}

#[cfg(test)]
pub(super) fn run_save_conflict_for_test(request: SaveConflict) -> Result<(), String> {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        WorkerTaskPlugin::<SaveConflictOutcome>::default(),
    ))
    .add_systems(Update, submit_save_conflict.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("account.profile-transfer").unwrap(),
            request,
            PendingSaveConflict,
        ))
        .id();
    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<SaveConflictOutcome>(entity).is_some()
        })
        .expect("save conflict timed out");
    app.world_mut()
        .get_mut::<SaveConflictOutcome>(entity)
        .unwrap()
        .0
        .take()
        .unwrap()
}
