use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use vmux_ecs::record::Receipt;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    CancelToken, JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};

use super::db::AccountDb;
use crate::storage::{LocalAccountStorage, PreparedProfileDirectory};
#[cfg(feature = "profile-sync")]
use crate::sync_runtime::store::{PendingEnqueued, PendingRecord, SyncDb, SyncTx};
use crate::{Commit, WriteFailure, WriteRequest};

pub(super) struct LocalWritePlugin;

impl Plugin for LocalWritePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkerTaskPlugin::<WriteOutcome>::default())
            .add_systems(Update, submit.in_set(JobSet::Submit));
    }
}

struct EncodedRecords {
    entries: Vec<(String, String)>,
    receipt: Receipt,
}

impl TryFrom<&WriteRequest> for EncodedRecords {
    type Error = WriteFailure;

    fn try_from(request: &WriteRequest) -> Result<Self, Self::Error> {
        let mut entries = Vec::new();
        let mut receipt = None;
        let mut bytes = 0usize;
        if request.records.len() > 4096 || request.operation_id.is_nil() {
            return Err(WriteFailure::Storage("invalid account write".into()));
        }
        for record in &request.records {
            if !bool::from(record) {
                return Err(WriteFailure::Storage("invalid account record".into()));
            }
            let value = serde_json::to_string(record)
                .map_err(|error| WriteFailure::Storage(error.to_string()))?;
            bytes += value.len();
            if bytes > 16 * 1024 * 1024 {
                return Err(WriteFailure::Storage("account records exceed limit".into()));
            }
            if record.id == request.target_id {
                receipt = Some(Receipt {
                    operation_id: request.operation_id,
                    entity_id: record.id,
                    revision: record.revision,
                });
            }
            entries.push((record.id.to_string(), value));
        }
        let receipt = receipt
            .ok_or_else(|| WriteFailure::Storage("account write target is missing".into()))?;
        Ok(Self { entries, receipt })
    }
}

#[derive(Component, Clone)]
pub(super) struct WriteJob {
    pub(super) data: PathBuf,
    pub(super) request: WriteRequest,
}

#[derive(Component)]
pub(super) struct WriteOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct WriteOutcome(pub(super) Option<Result<Commit, WriteFailure>>);

impl TryFrom<(Transaction<'_>, &WriteRequest, EncodedRecords, &CancelToken)> for Commit {
    type Error = WriteFailure;

    fn try_from(
        (tx, request, encoded, cancel): (
            Transaction<'_>,
            &WriteRequest,
            EncodedRecords,
            &CancelToken,
        ),
    ) -> Result<Self, Self::Error> {
        let EncodedRecords { entries, receipt } = encoded;
        let current = tx
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        if current != request.generation {
            return Err(WriteFailure::Conflict);
        }
        let generation = current
            .checked_add(1)
            .filter(|v| *v <= i64::MAX as u64)
            .ok_or_else(|| WriteFailure::Storage("account store generation exhausted".into()))?;
        tx.execute("delete from records", [])
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        for (id, value) in entries {
            if cancel.is_canceled() {
                return Err(WriteFailure::Storage("account IO canceled".into()));
            }
            tx.execute(
                "insert into records (id, value) values (?1, ?2)",
                params![id, value],
            )
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        }
        let value =
            serde_json::to_string(&receipt).map_err(|e| WriteFailure::Storage(e.to_string()))?;
        tx.execute(
            "insert into operations (id, intent, generation, receipt) values (?1, ?2, ?3, ?4)",
            params![
                request.operation_id.to_string(),
                request.intent,
                generation,
                value
            ],
        )
        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        tx.execute(
            "update store_meta set generation = ?1 where id = 1",
            [generation],
        )
        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        if cancel.is_canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        #[cfg(feature = "profile-sync")]
        {
            if let Some(outbound) = &request.outbound {
                PendingEnqueued::try_from((SyncTx(&tx), outbound))
                    .map_err(WriteFailure::Storage)?;
            }
            if let Some((scope, change)) = request.scope.as_ref().zip(request.checkpoint.as_ref()) {
                if let Some(operation) = change.resolves {
                    let pending = PendingRecord::try_from((SyncTx(&tx), &scope.origin, operation))
                        .map_err(WriteFailure::Storage)?
                        .0
                        .ok_or_else(|| WriteFailure::Storage("Profile conflict changed".into()))?;
                    let conflict_rev = pending.conflict.as_ref().map_or(0, |r| r.revision);
                    if !pending.conflicted
                        || pending.profile_id != request.target_id
                        || conflict_rev != change.remote_revision
                    {
                        return Err(WriteFailure::Storage("Profile conflict changed".into()));
                    }
                }
                let target_id = request.target_id.to_string();
                let account = scope.origin.account.to_string();
                let server = &scope.origin.server;
                tx.execute(
                    "delete from profile_outbox where profile_id=?1 and server=?2 and account_id=?3 and json_extract(value,'$.local_revision') <= ?4",
                    params![target_id, server, account, change.through_local_revision],
                )
                .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                tx.execute(
                    SyncTx::CHECKPOINT_SQL,
                    params![
                        target_id,
                        server,
                        account,
                        change.remote_revision,
                        receipt.revision,
                        change.deleted
                    ],
                )
                .map_err(|e| WriteFailure::Storage(e.to_string()))?;
            }
        }
        tx.commit()
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        Ok(Self {
            generation,
            receipt,
            replayed: false,
        })
    }
}

fn submit(
    pending: Populated<
        (Entity, &WriteJob, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<WriteOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<WriteJob>();
            continue;
        }
        let data = job.data.clone();
        let request = job.request.clone();
        if !WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| -> Result<Commit, WriteFailure> {
                    if cancel.is_canceled() {
                        return Err(WriteFailure::Storage("account IO canceled".into()));
                    }
                    <()>::try_from(&LocalAccountStorage(&data, &cancel))
                        .map_err(WriteFailure::Storage)?;
                    let conn = Connection::open(data.join("accounts.sqlite"))
                        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                    let mut db = AccountDb::try_from(conn).map_err(WriteFailure::Storage)?;
                    #[cfg(feature = "profile-sync")]
                    db.0.execute_batch(SyncDb::SCHEMA_SQL)
                        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                    let tx =
                        db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                    let previous = tx
                        .query_row(
                            "select intent, generation, receipt from operations where id = ?1",
                            [request.operation_id.to_string()],
                            |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, u64>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            },
                        )
                        .optional()
                        .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                    if let Some((intent, generation, value)) = previous {
                        if intent != request.intent {
                            return Err(WriteFailure::Conflict);
                        }
                        let receipt: Receipt = serde_json::from_str(&value)
                            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                        return Ok(Commit {
                            generation,
                            receipt,
                            replayed: true,
                        });
                    }
                    let encoded = EncodedRecords::try_from(&request)?;
                    let mut directory = PreparedProfileDirectory::try_from((
                        data.as_path(),
                        request.directory.as_deref(),
                        request.exclusive,
                        &cancel,
                    ))?;
                    let commit = Commit::try_from((tx, &request, encoded, &cancel))?;
                    directory.created = None;
                    Ok(commit)
                })();
                WriteOutcome(Some(result))
            },
        ))
        .0
        {
            continue;
        }
        commands
            .entity(entity)
            .try_remove::<WriteJob>()
            .try_insert((
                OperationState::Running,
                WriteOwner(parent.map(ChildOf::parent)),
            ));
    }
}
