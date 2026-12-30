use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{TransactionBehavior, params};

use crate::model::{DbError, Migration, Outcome};
use crate::storage::{OpenedConnection, SqliteConnection, SqliteTarget};

const CREATE_MIGRATIONS_TABLE: &str = "CREATE TABLE IF NOT EXISTS _vmux_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at INTEGER NOT NULL
);";

pub(crate) struct SqliteMigrator {
    pub(crate) target: SqliteTarget,
    pub(crate) migrations: Vec<Migration>,
}

impl TryFrom<SqliteMigrator> for Outcome {
    type Error = DbError;

    fn try_from(request: SqliteMigrator) -> Result<Self, Self::Error> {
        let mut previous = 0u32;
        for migration in &request.migrations {
            if migration.version == 0 || migration.version <= previous {
                return Err(DbError::InvalidMigrationOrder);
            }
            previous = migration.version;
        }
        let OpenedConnection {
            mut conn,
            wal_enabled,
        } = OpenedConnection::try_from(SqliteConnection(request.target))?;
        conn.execute_batch(CREATE_MIGRATIONS_TABLE)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let mut applied_versions = BTreeSet::new();
        {
            let mut stmt = conn
                .prepare("SELECT version FROM _vmux_migrations ORDER BY version ASC")
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            let mut rows = stmt
                .query([])
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            while let Some(row) = rows
                .next()
                .map_err(|error| DbError::Sqlite(error.to_string()))?
            {
                let version: u32 = row
                    .get(0)
                    .map_err(|error| DbError::Sqlite(error.to_string()))?;
                applied_versions.insert(version);
            }
        }
        let mut current_version = applied_versions.last().copied().unwrap_or(0);
        let mut applied = 0usize;
        for migration in request.migrations {
            if applied_versions.contains(&migration.version) {
                continue;
            }
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| DbError::MigrationFailed {
                    version: migration.version,
                    reason: error.to_string(),
                })?;
            tx.execute_batch(&migration.sql)
                .map_err(|error| DbError::MigrationFailed {
                    version: migration.version,
                    reason: error.to_string(),
                })?;
            let applied_at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            tx.execute(
                "INSERT INTO _vmux_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                params![migration.version, migration.name, applied_at],
            )
            .map_err(|error| DbError::MigrationFailed {
                version: migration.version,
                reason: error.to_string(),
            })?;
            tx.commit().map_err(|error| DbError::MigrationFailed {
                version: migration.version,
                reason: error.to_string(),
            })?;
            applied_versions.insert(migration.version);
            current_version = current_version.max(migration.version);
            applied += 1;
        }
        Ok(Self::Migrated {
            version: current_version,
            applied,
            wal_enabled,
        })
    }
}
