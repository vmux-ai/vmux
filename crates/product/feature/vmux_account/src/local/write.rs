use std::path::{Path, PathBuf};

#[cfg(feature = "profile-sync")]
use rusqlite::Transaction;
use rusqlite::{Connection, TransactionBehavior, params};
use vmux_ecs::record::Receipt;
use vmux_job::{CancelToken, Job};

use super::db::AccountDb;
use crate::{Commit, WriteFailure, WriteRequest};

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

#[derive(Clone)]
pub(super) struct WriteJob {
    pub(super) data: PathBuf,
    pub(super) request: WriteRequest,
}

impl Job for WriteJob {
    type Output = Result<Commit, WriteFailure>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        std::fs::create_dir_all(&self.data)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let mut db = AccountDb(
            Connection::open(self.data.join("accounts.sqlite"))
                .map_err(|error| WriteFailure::Storage(error.to_string()))?,
        );
        db.ensure_schema().map_err(WriteFailure::Storage)?;
        #[cfg(feature = "profile-sync")]
        crate::sync_runtime::store::SyncDb::create_tables(&db.0).map_err(WriteFailure::Storage)?;
        let transaction =
            db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if let Some(replayed) = AccountDb::replay_operation(&transaction, &self.request)? {
            return Ok(replayed);
        }
        let current = transaction
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if current != self.request.generation {
            return Err(WriteFailure::Conflict);
        }
        let generation = current
            .checked_add(1)
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or_else(|| WriteFailure::Storage("account store generation exhausted".into()))?;
        let EncodedRecords {
            entries: encoded,
            receipt,
        } = EncodedRecords::try_from(&self.request)?;
        let mut directory = match &self.request.directory {
            Some(id) => Self::create_directory(&self.data, id, self.request.exclusive, cancel)?,
            None => NewDirectory { created: None },
        };
        transaction
            .execute("delete from records", [])
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        for (id, value) in encoded {
            if cancel.is_canceled() {
                return Err(WriteFailure::Storage("account IO canceled".into()));
            }
            transaction
                .execute(
                    "insert into records (id, value) values (?1, ?2)",
                    params![id, value],
                )
                .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        }
        let value = serde_json::to_string(&receipt)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        transaction
            .execute(
                "insert into operations (id, intent, generation, receipt) values (?1, ?2, ?3, ?4)",
                params![
                    self.request.operation_id.to_string(),
                    self.request.intent,
                    generation,
                    value
                ],
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        transaction
            .execute(
                "update store_meta set generation = ?1 where id = 1",
                [generation],
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if cancel.is_canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        #[cfg(feature = "profile-sync")]
        self.write_sync(&transaction, receipt.revision)?;
        transaction
            .commit()
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        directory.created = None;
        Ok(Commit {
            generation,
            receipt,
            replayed: false,
        })
    }
}

impl WriteJob {
    #[cfg(feature = "profile-sync")]
    fn write_sync(&self, transaction: &Transaction<'_>, revision: u64) -> Result<(), WriteFailure> {
        let sync_tx = crate::sync_runtime::store::SyncTx(transaction);
        if let Some(outbound) = &self.request.outbound {
            sync_tx.enqueue(outbound).map_err(WriteFailure::Storage)?;
        }
        let Some((scope, change)) = self
            .request
            .scope
            .as_ref()
            .zip(self.request.checkpoint.as_ref())
        else {
            return Ok(());
        };
        if let Some(operation) = change.resolves {
            let pending = sync_tx
                .entry(&scope.origin, operation)
                .map_err(WriteFailure::Storage)?
                .ok_or_else(|| WriteFailure::Storage("Profile conflict changed".into()))?;
            let conflict_rev = pending
                .conflict
                .as_ref()
                .map_or(0, |record| record.revision);
            if !pending.conflicted
                || pending.profile_id != self.request.target_id
                || conflict_rev != change.remote_revision
            {
                return Err(WriteFailure::Storage("Profile conflict changed".into()));
            }
        }
        transaction
            .execute(
                "delete from profile_outbox where profile_id=?1 and server=?2 and account_id=?3 and json_extract(value,'$.local_revision') <= ?4",
                params![self.request.target_id.to_string(), scope.origin.server, scope.origin.account.to_string(), change.through_local_revision],
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        sync_tx
            .checkpoint(
                &scope.origin,
                self.request.target_id,
                change.remote_revision,
                revision,
                change.deleted,
            )
            .map_err(WriteFailure::Storage)
    }

    fn create_directory(
        data: &Path,
        id: &str,
        exclusive: bool,
        cancel: &CancelToken,
    ) -> Result<NewDirectory, WriteFailure> {
        if id.is_empty()
            || !id.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            })
        {
            return Err(WriteFailure::Storage(
                "invalid profile directory identity".into(),
            ));
        }
        if cancel.is_canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        let root = data.join("profiles");
        std::fs::create_dir_all(&root).map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let path = root.join(id);
        match std::fs::create_dir(&path) {
            Ok(()) => Ok(NewDirectory {
                created: Some(path),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && !exclusive => {
                let metadata = path
                    .symlink_metadata()
                    .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                if metadata.is_dir() && !metadata.file_type().is_symlink() {
                    Ok(NewDirectory { created: None })
                } else {
                    Err(WriteFailure::Storage("invalid profile directory".into()))
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(WriteFailure::Conflict)
            }
            Err(error) => Err(WriteFailure::Storage(error.to_string())),
        }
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
