use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use vmux_ecs::record::Receipt;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, JobSet, Lane,
};

use super::db::AccountDb;
use crate::{Commit, WriteFailure, WriteRequest};

pub(super) struct LocalWritePlugin;

impl Plugin for LocalWritePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<WriteOutcome>::default())
            .add_systems(
                Update,
                submit
                    .in_set(JobSet::Submit)
                    .run_if(any_with_component::<WriteJob>),
            );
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
        let sync_tx = crate::sync_runtime::store::SyncTx(tx);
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
        prepare_dir: impl FnOnce() -> Result<NewDirectory, WriteFailure>,
    ) -> Result<Commit, WriteFailure> {
        self.db.ensure_schema().map_err(WriteFailure::Storage)?;
        #[cfg(feature = "profile-sync")]
        crate::sync_runtime::store::SyncDb::create_tables(&self.db.0)
            .map_err(WriteFailure::Storage)?;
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

type PendingWrites<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static WriteJob,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (With<Operation>, Without<BlockingTaskRunning<WriteOutcome>>),
>;

fn submit(pending: PendingWrites, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<WriteJob>();
            continue;
        }
        let data = job.data.clone();
        let request = job.request.clone();
        if !submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| -> Result<Commit, WriteFailure> {
                if cancel.is_canceled() {
                    return Err(WriteFailure::Storage("account IO canceled".into()));
                }
                std::fs::create_dir_all(&data).map_err(|e| WriteFailure::Storage(e.to_string()))?;
                let conn = Connection::open(data.join("accounts.sqlite"))
                    .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                let dir_id = request.directory.clone();
                let exclusive = request.exclusive;
                let writer = AccountWriter {
                    db: AccountDb(conn),
                    request,
                };
                writer.commit(&cancel, || {
                    let Some(id) = &dir_id else {
                        return Ok(NewDirectory { created: None });
                    };
                    let valid = !id.is_empty()
                        && id
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                    if !valid {
                        return Err(WriteFailure::Storage(
                            "invalid profile directory identity".into(),
                        ));
                    }
                    if cancel.is_canceled() {
                        return Err(WriteFailure::Storage("account IO canceled".into()));
                    }
                    let root = data.join("profiles");
                    std::fs::create_dir_all(&root)
                        .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                    let path = root.join(id);
                    match std::fs::create_dir(&path) {
                        Ok(()) => Ok(NewDirectory {
                            created: Some(path),
                        }),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && !exclusive => {
                            let meta = path
                                .symlink_metadata()
                                .map_err(|e| WriteFailure::Storage(e.to_string()))?;
                            if meta.is_dir() && !meta.file_type().is_symlink() {
                                Ok(NewDirectory { created: None })
                            } else {
                                Err(WriteFailure::Storage("invalid profile directory".into()))
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                            Err(WriteFailure::Conflict)
                        }
                        Err(e) => Err(WriteFailure::Storage(e.to_string())),
                    }
                })
            })();
            WriteOutcome(Some(result))
        }) {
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

struct NewDirectory {
    created: Option<PathBuf>,
}

impl Drop for NewDirectory {
    fn drop(&mut self) {
        if let Some(path) = &self.created {
            let _ = std::fs::remove_dir(path);
        }
    }
}
