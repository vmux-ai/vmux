use std::marker::PhantomData;
use std::path::PathBuf;
#[cfg(test)]
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::record::Record;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use super::TaskOwner;
use super::store::{SyncDb, SyncTx};
use crate::sync::{Checkpoint, Origin};

pub(super) struct SettlementJobsPlugin;

impl bevy_app::Plugin for SettlementJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<AcknowledgeOutcome>::default(),
            BlockingTaskPlugin::<SaveConflictOutcome>::default(),
        ))
        .add_observer(wake::<PendingAcknowledge>)
        .add_observer(wake::<PendingSaveConflict>)
        .add_systems(
            Update,
            (
                submit_acknowledge.run_if(any_with_component::<PendingAcknowledge>),
                submit_save_conflict.run_if(any_with_component::<PendingSaveConflict>),
            )
                .in_set(JobSet::Submit),
        );
    }
}

fn wake<T: Component>(_input: On<Add<T>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

#[derive(Component, Clone)]
pub(super) struct Acknowledge {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) receipt: vmux_ecs::record::Receipt,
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

type PendingAcks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Acknowledge,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        With<PendingAcknowledge>,
        Without<BlockingTaskRunning<AcknowledgeOutcome>>,
    ),
>;

type PendingSaveConflicts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static SaveConflict,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        With<PendingSaveConflict>,
        Without<BlockingTaskRunning<SaveConflictOutcome>>,
    ),
>;

fn submit_acknowledge(pending: PendingAcks, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingAcknowledge>();
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<Checkpoint, String> {
                let mut db = SyncDb(
                    Connection::open(job.data.join("accounts.sqlite"))
                        .map_err(|error| error.to_string())?,
                );
                db.ensure_schema()?;
                let transaction =
                    db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                        .map_err(|error| error.to_string())?;
                let tx = SyncTx(&transaction);
                let pending = tx
                    .entry(&job.origin, job.receipt.operation_id)?
                    .ok_or("outbound operation disappeared")?;
                if pending.profile_id != job.receipt.entity_id
                    || pending
                        .base_revision
                        .and_then(|revision| revision.checked_add(1))
                        != Some(job.receipt.revision)
                {
                    return Err("receipt does not match the sealed operation".into());
                }
                tx.checkpoint(
                    &job.origin,
                    pending.profile_id,
                    job.receipt.revision,
                    pending.local_revision,
                    pending.name.is_none(),
                )?;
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
                let checkpoint = tx
                    .state(&job.origin, pending.profile_id)?
                    .ok_or("Profile checkpoint disappeared")?;
                transaction.commit().map_err(|error| error.to_string())?;
                Ok(checkpoint)
            })();
            AcknowledgeOutcome(Some(result))
        }) {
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
    pending: PendingSaveConflicts,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingSaveConflict>();
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<(), String> {
                let mut db = SyncDb(
                    Connection::open(job.data.join("accounts.sqlite"))
                        .map_err(|error| error.to_string())?,
                );
                db.ensure_schema()?;
                let transaction =
                    db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                        .map_err(|error| error.to_string())?;
                let tx = SyncTx(&transaction);
                let mut pending = tx
                    .entry(&job.origin, job.operation)?
                    .ok_or("outbound operation disappeared")?;
                pending.conflict = job.current;
                pending.conflicted = true;
                let value = serde_json::to_string(&pending).map_err(|error| error.to_string())?;
                transaction
                    .execute(
                        "update profile_outbox set value=?2 where id=?1",
                        params![pending.operation_id.to_string(), value],
                    )
                    .map_err(|error| error.to_string())?;
                transaction.commit().map_err(|error| error.to_string())
            })();
            SaveConflictOutcome(Some(result))
        }) {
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
        BlockingTaskPlugin::<AcknowledgeOutcome>::default(),
    ))
    .add_systems(Update, submit_acknowledge.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            Operation::bundle("account.profile-transfer").unwrap(),
            request,
            PendingAcknowledge,
        ))
        .id();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if let Some(mut outcome) = app.world_mut().get_mut::<AcknowledgeOutcome>(entity) {
            return outcome.0.take().unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "acknowledge timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
pub(super) fn run_save_conflict_for_test(request: SaveConflict) -> Result<(), String> {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        BlockingTaskPlugin::<SaveConflictOutcome>::default(),
    ))
    .add_systems(Update, submit_save_conflict.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            Operation::bundle("account.profile-transfer").unwrap(),
            request,
            PendingSaveConflict,
        ))
        .id();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if let Some(mut outcome) = app.world_mut().get_mut::<SaveConflictOutcome>(entity) {
            return outcome.0.take().unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "save conflict timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
