use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

pub(super) struct AccountDb(pub(super) Connection);

impl AccountDb {
    const SCHEMA_BIT: u32 = 1;
}

impl TryFrom<Connection> for AccountDb {
    type Error = String;

    fn try_from(connection: Connection) -> Result<Self, Self::Error> {
        connection
            .busy_timeout(Duration::from_millis(500))
            .map_err(|error| error.to_string())?;
        connection
            .execute_batch("pragma foreign_keys = on; pragma synchronous = normal;")
            .map_err(|error| error.to_string())?;
        let version: u32 = connection
            .query_row("pragma user_version", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        let mut db = Self(connection);
        if version & Self::SCHEMA_BIT == 0 {
            db.0.execute_batch("pragma journal_mode = wal;")
                .map_err(|error| error.to_string())?;
            let transaction =
                db.0.transaction_with_behavior(TransactionBehavior::Immediate)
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
        Ok(db)
    }
}
