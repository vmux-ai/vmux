use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use vmux_ecs::record::Receipt;

use crate::{Commit, WriteFailure, WriteRequest};

pub(super) struct AccountDb(pub(super) Connection);

impl AccountDb {
    const SCHEMA_BIT: u32 = 1;

    pub(super) fn ensure_schema(&mut self) -> Result<(), String> {
        self.0
            .busy_timeout(Duration::from_millis(500))
            .map_err(|error| error.to_string())?;
        self.0
            .execute_batch("pragma foreign_keys = on; pragma synchronous = normal;")
            .map_err(|error| error.to_string())?;
        let version: u32 = self
            .0
            .query_row("pragma user_version", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if version & Self::SCHEMA_BIT == 0 {
            self.0
                .execute_batch("pragma journal_mode = wal;")
                .map_err(|error| error.to_string())?;
            let transaction = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| error.to_string())?;
            let current: u32 = transaction
                .query_row("pragma user_version", [], |row| row.get(0))
                .map_err(|error| error.to_string())?;
            if current & Self::SCHEMA_BIT == 0 {
                let next = current | Self::SCHEMA_BIT;
                transaction
                    .execute_batch(&format!(
                        "create table if not exists store_meta (id integer primary key check (id = 1), generation integer not null check (generation >= 0));
                         insert or ignore into store_meta values (1, 0);
                         create table if not exists records (id text primary key, value text not null);
                         create table if not exists operations (id text primary key, intent text not null, generation integer not null, receipt text not null);
                         pragma user_version = {next};",
                    ))
                    .map_err(|error| error.to_string())?;
            }
            transaction.commit().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(super) fn replay_operation(
        transaction: &Transaction<'_>,
        request: &WriteRequest,
    ) -> Result<Option<Commit>, WriteFailure> {
        let previous = transaction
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
        let Some((intent, generation, value)) = previous else {
            return Ok(None);
        };
        if intent != request.intent {
            return Err(WriteFailure::Conflict);
        }
        let receipt: Receipt = serde_json::from_str(&value)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        Ok(Some(Commit {
            generation,
            receipt,
            replayed: true,
        }))
    }
}
