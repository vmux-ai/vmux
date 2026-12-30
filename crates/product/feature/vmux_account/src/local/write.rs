use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use vmux_ecs::record::Receipt;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, JobWake, Lane,
};

use super::db::AccountDb;
use crate::storage::{LocalAccountStorage, PreparedProfileDirectory, ProfileDirectoryCreator};
#[cfg(feature = "profile-sync")]
use crate::sync_runtime::store::{SyncDb, SyncTx};
use crate::{Commit, WriteFailure, WriteRequest};

pub(super) struct LocalWritePlugin;

impl Plugin for LocalWritePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<WriteOutcome>::default())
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
            if !record.is_valid() {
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

#[cfg(feature = "profile-sync")]
struct SyncWriteRecord {
    outbound: Option<crate::sync::Pending>,
    scope: Option<crate::sync::ExpectedScope>,
    checkpoint: Option<crate::sync::CheckpointChange>,
    target_id: uuid::Uuid,
    revision: u64,
}

#[cfg(feature = "profile-sync")]
impl SyncWriteRecord {
    fn apply(self, tx: &rusqlite::Transaction<'_>) -> Result<(), WriteFailure> {
        let sync_tx = SyncTx(tx);
        if let Some(outbound) = &self.outbound {
            sync_tx.enqueue(outbound).map_err(WriteFailure::Storage)?;
        }
        let Some((scope, change)) = self.scope.as_ref().zip(self.checkpoint.as_ref()) else {
            return Ok(());
        };
        if let Some(operation) = change.resolves {
            let pending = sync_tx
                .entry(&scope.origin, operation)
                .map_err(WriteFailure::Storage)?
                .ok_or_else(|| WriteFailure::Storage("Profile conflict changed".into()))?;
            let conflict_rev = pending.conflict.as_ref().map_or(0, |r| r.revision);
            if !pending.conflicted
                || pending.profile_id != self.target_id
                || conflict_rev != change.remote_revision
            {
                return Err(WriteFailure::Storage("Profile conflict changed".into()));
            }
        }
        tx.execute(
            "delete from profile_outbox where profile_id=?1 and server=?2 and account_id=?3 and json_extract(value,'$.local_revision') <= ?4",
            params![
                self.target_id.to_string(),
                scope.origin.server,
                scope.origin.account.to_string(),
                change.through_local_revision
            ],
        )
        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        sync_tx
            .checkpoint(
                &scope.origin,
                self.target_id,
                change.remote_revision,
                self.revision,
                change.deleted,
            )
            .map_err(WriteFailure::Storage)
    }
}

struct AccountWriter {
    db: AccountDb,
    request: WriteRequest,
}

impl AccountWriter {
    fn commit(
        mut self,
        cancel: &CancelToken,
        prepare_dir: impl FnOnce() -> Result<PreparedProfileDirectory, WriteFailure>,
    ) -> Result<Commit, WriteFailure> {
        self.db.ensure_schema().map_err(WriteFailure::Storage)?;
        #[cfg(feature = "profile-sync")]
        SyncDb::create_tables(&self.db.0).map_err(WriteFailure::Storage)?;
        let tx = self
            .db
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        if let Some(replayed) = AccountDb::replay_operation(&tx, &self.request)? {
            return Ok(replayed);
        }
        let current = tx
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        if current != self.request.generation {
            return Err(WriteFailure::Conflict);
        }
        let generation = current
            .checked_add(1)
            .filter(|v| *v <= i64::MAX as u64)
            .ok_or_else(|| WriteFailure::Storage("account store generation exhausted".into()))?;
        let EncodedRecords { entries, receipt } = EncodedRecords::try_from(&self.request)?;
        let mut directory = prepare_dir()?;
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
                self.request.operation_id.to_string(),
                self.request.intent,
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
        SyncWriteRecord {
            outbound: self.request.outbound,
            scope: self.request.scope,
            checkpoint: self.request.checkpoint,
            target_id: self.request.target_id,
            revision: receipt.revision,
        }
        .apply(&tx)?;
        tx.commit()
            .map_err(|e| WriteFailure::Storage(e.to_string()))?;
        directory.created = None;
        Ok(Commit {
            generation,
            receipt,
            replayed: false,
        })
    }
}

fn submit(
    pending: Populated<
        (Entity, &WriteJob, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<BlockingTaskRunning<WriteOutcome>>),
    >,
    runtime: Res<BlockingRuntime>,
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
        if !BlockingTaskSpawned::from((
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
                    LocalAccountStorage(&data)
                        .ensure_root()
                        .map_err(WriteFailure::Storage)?;
                    let conn = Connection::open(data.join("accounts.sqlite"))
                        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                    let dir_id = request.directory.clone();
                    let exclusive = request.exclusive;
                    let writer = AccountWriter {
                        db: AccountDb(conn),
                        request,
                    };
                    writer.commit(&cancel, || {
                        ProfileDirectoryCreator(&data).prepare(
                            dir_id.as_deref(),
                            exclusive,
                            &cancel,
                        )
                    })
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
