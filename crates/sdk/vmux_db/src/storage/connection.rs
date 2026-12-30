use std::fs;
use std::sync::Mutex;
use std::time::Duration;

use bevy_ecs::prelude::*;
use rusqlite::{Connection, OpenFlags};

use crate::model::{DbError, Outcome};
use crate::storage::SqliteTarget;

const BUSY_TIMEOUT_MS: u64 = 5_000;

#[derive(Component)]
pub(crate) struct DbMemoryAnchor {
    pub(crate) _connection: Mutex<Connection>,
}

pub(crate) struct SqliteConnection(pub(crate) SqliteTarget);

pub(crate) struct OpenedConnection {
    pub(crate) conn: Connection,
    pub(crate) wal_enabled: bool,
}

impl TryFrom<SqliteConnection> for OpenedConnection {
    type Error = DbError;

    fn try_from(connection: SqliteConnection) -> Result<Self, Self::Error> {
        let conn = match &connection.0 {
            SqliteTarget::File(path) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)
                        .map_err(|error| DbError::Sqlite(error.to_string()))?;
                }
                Connection::open(path).map_err(|error| DbError::Sqlite(error.to_string()))?
            }
            SqliteTarget::Memory(name) => {
                if name.is_empty() {
                    return Err(DbError::InvalidQuery(
                        "memory database name must not be empty".to_string(),
                    ));
                }
                let mut encoded = String::with_capacity(name.len() * 2);
                for byte in name.as_bytes() {
                    encoded.push_str(&format!("{byte:02x}"));
                }
                let uri = format!("file:vmux_mem_{encoded}?mode=memory&cache=shared");
                let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_URI;
                Connection::open_with_flags(&uri, flags)
                    .map_err(|error| DbError::Sqlite(error.to_string()))?
            }
        };
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let wal_enabled = if matches!(connection.0, SqliteTarget::File(_)) {
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
            )
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
            let mode: String = conn
                .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            mode.eq_ignore_ascii_case("wal")
        } else {
            conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            false
        };
        Ok(Self { conn, wal_enabled })
    }
}

impl TryFrom<SqliteConnection> for DbMemoryAnchor {
    type Error = DbError;

    fn try_from(connection: SqliteConnection) -> Result<Self, Self::Error> {
        let opened = OpenedConnection::try_from(connection)?;
        Ok(Self {
            _connection: Mutex::new(opened.conn),
        })
    }
}

impl TryFrom<SqliteConnection> for Outcome {
    type Error = DbError;

    fn try_from(connection: SqliteConnection) -> Result<Self, Self::Error> {
        let SqliteTarget::File(path) = &connection.0 else {
            return Ok(Self::Checkpointed);
        };
        if !path.exists() {
            return Ok(Self::Checkpointed);
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        Ok(Self::Checkpointed)
    }
}
